/**
 * The composer lens: a fold that mirrors and squeezes the backdrop along the
 * edge, and a thin rim light. The values are the approved composer tuning; the
 * formulas are the gpui lens's.
 *
 * The fold is as deep as the corner radius and no deeper, whatever the
 * surface's size. Every point it bends then lies nearest to one edge, so the
 * bend has no crease, and the four corners and four edges are the same at every
 * size: growing the surface only moves them apart.
 */
export const LENS = {
  frost: 7.21, fold: 2.95, bezel: 22, rim: 0.8, specular: 0.31, fresnel: 0.04, focus: 3.4, ambient: -0.02, halo: 0.09, light: 115,
} as const;

const LIGHT_X = Math.cos((LENS.light * Math.PI) / 180);
const LIGHT_Y = -Math.sin((LENS.light * Math.PI) / 180);
const GLOW_LENGTH = 2.25;
/** Device-pixel supersampling offsets of the rim. */
const TAPS = [[0.125, 0.375], [-0.375, 0.125], [-0.125, -0.375], [0.375, -0.125]] as const;
/** The corner radius the images are drawn at. The bend is proportional to the radius, so other radii scale them. */
export const LENS_RADIUS = 30;
/** Displacement reaches a quarter of the scale each way, which keeps the map's alpha clear of zero. */
export const lensScale = (radius: number) => radius * 4;

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

interface Depth { depth: number; nx: number; ny: number }

/** Depth inside a `size` square with corners of `radius`, and the outward normal there. */
function depthAt(x: number, y: number, size: number, radius: number): Depth {
  const half = size / 2;
  const sx = x < half ? -1 : 1;
  const sy = y < half ? -1 : 1;
  const qx = Math.abs(x - half) - (half - radius);
  const qy = Math.abs(y - half) - (half - radius);
  if (qx > 0 && qy > 0) {
    const length = Math.hypot(qx, qy);
    return { depth: radius - length, nx: (sx * qx) / length, ny: (sy * qy) / length };
  }
  return qx > qy ? { depth: radius - qx, nx: sx, ny: 0 } : { depth: radius - qy, nx: 0, ny: sy };
}

/** RGBA pixels of one tile of the bend map, taken from the smallest surface with this radius. */
export function bendTile(radius: number, dpr: number, left: number, top: number, width: number, height: number) {
  const w = Math.max(1, Math.round(width * dpr));
  const h = Math.max(1, Math.round(height * dpr));
  const pixels = new Uint8ClampedArray(w * h * 4);
  for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) {
    const { depth, nx, ny } = depthAt(left + (i + 0.5) / dpr, top + (j + 0.5) / dpr, radius * 2 + 2, radius);
    const bend = Math.max(1 - Math.max(depth, 0) / radius, 0) ** LENS.fold * 255 / 4;
    // Horizontal in grey, vertical in alpha: the browser converts map colours to the display's space, which leaves both alone.
    const grey = 127.5 - nx * bend;
    pixels.set([grey, grey, grey, 127.5 - ny * bend], (j * w + i) * 4);
  }
  return { pixels, w, h };
}

function erf(x: number): number {
  const y = x * (1.128379 + 0.1009 * x * x);
  return 1 - 2 / (Math.exp(2 * clamp(y, -15, 15)) + 1);
}

/** Light added at one point of the rim, 0 to 1, and how much of the backdrop still shows. */
function rimAt(x: number, y: number, size: number, radius: number, dpr: number): [light: number, through: number] | null {
  const { depth, nx, ny } = depthAt(x, y, size, radius);
  if (depth <= 0) return null;
  const lobe = Math.max(nx * LIGHT_X + ny * LIGHT_Y, 1e-5) ** LENS.focus;
  const half = 0.25 / dpr;
  const core = clamp((LENS.rim * 0.886227) / (2 * half) * (erf((depth + half) / LENS.rim) - erf((depth - half) / LENS.rim)), 0, 1);
  const glow = Math.exp(-depth / (GLOW_LENGTH * LENS.rim)) * LENS.halo;
  const bezel = Math.min(LENS.bezel, radius);
  const inside = clamp(depth, 0, bezel);
  const rest = bezel - inside;
  const slope = (rest / Math.sqrt(Math.max(inside * (2 * bezel - inside), 1e-4 / dpr ** 2))) * (rest / bezel);
  const grazing = (1 - 1 / Math.sqrt(1 + slope * slope)) ** 4 * LENS.fresnel;
  const light = clamp(LENS.specular * lobe * (core + glow) + grazing, 0, 1);
  const shade = clamp(-LENS.ambient * (1 - clamp(lobe, 0, 1)) * core, 0, 1);
  return [light, (1 - shade) * (1 - light)];
}

/** RGBA pixels of the rim light on the smallest surface with this radius: a nine-slice border image. */
export function rimPixels(radius: number, dpr: number) {
  const size = radius * 2 + 2;
  const w = Math.round(size * dpr);
  const pixels = new Uint8ClampedArray(w * w * 4);
  for (let j = 0; j < w; j++) for (let i = 0; i < w; i++) {
    const taps = TAPS.map(([dx, dy]) => rimAt((i + 0.5 + dx) / dpr, (j + 0.5 + dy) / dpr, size, radius, dpr)).filter((tap) => tap !== null);
    if (!taps.length) continue;
    const light = taps.reduce((sum, tap) => sum + tap[0], 0) / taps.length;
    const alpha = 1 - taps.reduce((sum, tap) => sum + tap[1], 0) / taps.length;
    if (alpha <= 0.0005) continue;
    const grey = Math.min(1, light / alpha) * 255;
    pixels.set([grey, grey, grey, alpha * 255], (j * w + i) * 4);
  }
  return { pixels, w, h: w };
}
