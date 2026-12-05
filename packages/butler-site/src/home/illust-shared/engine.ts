// A two-ink halftone print, drawn on canvas.
// Same print as the page's ink bands: a blue plate at 15° and a pink plate at 75°, round dots of radius
// pitch × 0.76 × √density, the pink laid at 60% over the blue (so their overlap is the page's purple), and a
// key plate in the page's ink-black. The dot screens are fixed to the paper: shapes move, dots stay, and a moving
// tone changes the size of the dots it passes over. Solid ink (100%) is filled as a crisp shape.

export type Box = readonly [number, number, number, number];
export type Tone = number | ((x: number, y: number) => number);

const TAU = Math.PI * 2;
const SOLID = 0.985;
/** `data-raster="cpu"` on a plate's canvas keeps it off the GPU (used to measure the cost of drawing on the CPU). */
const RASTER = (canvas: HTMLCanvasElement): CanvasRenderingContext2DSettings => ({ willReadFrequently: canvas.dataset.raster === "cpu" });

/** One ink. `tint` replaces what the plate holds inside the path; `add` prints over it. */
export class Plate {
  /** Where this plate prints: its canvas, or a keeping sheet while one is being made. */
  context: CanvasRenderingContext2D;
  private readonly cos: number;
  private readonly sin: number;
  /** Dot pitch in design units. */
  pitch = 6;
  /** Screen origin (design units). */
  originX = 300;
  originY = 200;
  /** Ink take-up of this impression: every dot's density is multiplied by it. */
  gain = 1;
  /** Slow unevenness of the ink film, as on the page's bands. */
  mottle = 0;
  /** The part of the sheet being printed this frame: nothing outside it is drawn. */
  window: Box = [0, 0, 600, 400];

  constructor(readonly canvas: HTMLCanvasElement, angle: number, private readonly seed: number) {
    const context = canvas.getContext("2d", RASTER(canvas));
    if (!context) throw new Error("2d canvas unavailable");
    this.context = context;
    this.cos = Math.cos((angle * Math.PI) / 180);
    this.sin = Math.sin((angle * Math.PI) / 180);
  }

  erase(path: Path2D): void {
    const { context } = this;
    context.globalCompositeOperation = "destination-out";
    context.fill(path);
    context.globalCompositeOperation = "source-over";
  }

  tint(path: Path2D, tone: Tone, box: Box): void {
    this.erase(path);
    this.add(path, tone, box);
  }

  add(path: Path2D, tone: Tone, box: Box): void {
    const { context, window } = this;
    if (box[2] < window[0] || box[0] > window[2] || box[3] < window[1] || box[1] > window[3]) return;
    if (typeof tone === "number") {
      if (tone <= 0.004) return;
      if (tone >= SOLID) {
        context.fill(path);
        return;
      }
    }
    context.save();
    context.clip(path);
    context.beginPath();
    this.dots(tone, box);
    context.fill();
    context.restore();
  }

  /** Dots with no outline: a tone that fades to nothing by itself (a glow, a shadow). */
  spray(tone: Tone, box: Box): void {
    this.context.beginPath();
    this.dots(tone, box);
    this.context.fill();
  }

  private dots(tone: Tone, box: Box): void {
    const { context, cos, sin, pitch, originX, originY, gain, mottle, seed, window } = this;
    const reach = pitch * 0.8;
    const x0 = Math.max(box[0], window[0] - reach), y0 = Math.max(box[1], window[1] - reach), x1 = Math.min(box[2], window[2] + reach), y1 = Math.min(box[3], window[3] + reach);
    if (x0 > x1 || y0 > y1) return;
    const flat = typeof tone === "number" ? tone : -1;
    let iMin = Infinity, iMax = -Infinity, jMin = Infinity, jMax = -Infinity;
    for (const [x, y] of [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] as const) {
      const i = ((x - originX) * cos + (y - originY) * sin) / pitch;
      const j = (-(x - originX) * sin + (y - originY) * cos) / pitch;
      if (i < iMin) iMin = i;
      if (i > iMax) iMax = i;
      if (j < jMin) jMin = j;
      if (j > jMax) jMax = j;
    }
    const edge = pitch * 0.8;
    for (let i = Math.floor(iMin) - 1; i <= Math.ceil(iMax) + 1; i += 1) {
      for (let j = Math.floor(jMin) - 1; j <= Math.ceil(jMax) + 1; j += 1) {
        const x = originX + (i * cos - j * sin) * pitch;
        const y = originY + (i * sin + j * cos) * pitch;
        if (x < x0 - edge || x > x1 + edge || y < y0 - edge || y > y1 + edge) continue;
        let density = flat >= 0 ? flat : (tone as (x: number, y: number) => number)(x, y);
        if (density <= 0.004) continue;
        if (mottle) density *= 1 - mottle + mottle * Math.sin(x * 0.043 + y * 0.029 + seed * 1.7) * Math.sin(y * 0.051 - x * 0.017 + seed);
        density *= gain;
        const radius = pitch * 0.76 * Math.sqrt(density > 1 ? 1 : density);
        if (radius < 0.3) continue;
        context.moveTo(x + radius, y);
        context.arc(x, y, radius, 0, TAU);
      }
    }
  }
}

type Sheet = HTMLCanvasElement | OffscreenCanvas | ImageBitmap;

/** A part of the print that never changes, printed once and laid down from there afterwards. */
interface Kept {
  x: number;
  y: number;
  blue?: Sheet;
  pink?: Sheet;
}

export interface Inks {
  blue: string;
  pink: string;
  key: string;
}

/** The three plates over one sheet. Coordinates are design units (the sheet is `width` × `height` of them). */
export class Print {
  readonly blue: Plate;
  readonly pink: Plate;
  readonly key: CanvasRenderingContext2D;
  private scale = 1;
  private readonly keeping = new Map<string, Kept>();

  constructor(blue: HTMLCanvasElement, pink: HTMLCanvasElement, private readonly keyCanvas: HTMLCanvasElement, readonly width: number, readonly height: number) {
    this.blue = new Plate(blue, 15, 1);
    this.pink = new Plate(pink, 75, 2);
    const key = keyCanvas.getContext("2d", RASTER(keyCanvas));
    if (!key) throw new Error("2d canvas unavailable");
    this.key = key;
    for (const plate of [this.blue, this.pink]) {
      plate.originX = width / 2;
      plate.originY = height / 2;
    }
  }

  /** Sizes the canvases for `cssWidth` CSS px at `ratio` device px each. Returns true when anything changed. */
  resize(cssWidth: number, ratio: number): boolean {
    const scale = (cssWidth * ratio) / this.width;
    const w = Math.max(1, Math.round(this.width * scale));
    const h = Math.max(1, Math.round(this.height * scale));
    // The scale is this print's own: canvases that already have the right size (an element mounted again) still set it.
    const sized = this.keyCanvas.width === w && this.keyCanvas.height === h;
    if (sized && this.scale === scale) return false;
    this.scale = scale;
    if (sized) { this.forget(); return true; }
    this.forget();
    for (const canvas of [this.blue.canvas, this.pink.canvas, this.keyCanvas]) {
      canvas.width = w;
      canvas.height = h;
    }
    return true;
  }

  /** Starts an impression. With `window` (design units), only that part of the sheet is cleared and printed again. */
  begin(inks: Inks, pitch: number, window: Box | null): void {
    const { scale } = this, w = this.keyCanvas.width, h = this.keyCanvas.height;
    const x0 = window ? Math.max(0, Math.floor(window[0] * scale)) : 0, y0 = window ? Math.max(0, Math.floor(window[1] * scale)) : 0;
    const x1 = window ? Math.min(w, Math.ceil(window[2] * scale)) : w, y1 = window ? Math.min(h, Math.ceil(window[3] * scale)) : h;
    const part: Box = [x0 / scale, y0 / scale, x1 / scale, y1 / scale];
    for (const [context, ink] of [[this.blue.context, inks.blue], [this.pink.context, inks.pink], [this.key, inks.key]] as const) {
      context.save();
      context.setTransform(1, 0, 0, 1, 0, 0);
      // Whole device pixels, so the edge of the window never leaves a seam.
      context.beginPath();
      context.rect(x0, y0, x1 - x0, y1 - y0);
      context.clip();
      context.clearRect(x0, y0, x1 - x0, y1 - y0);
      context.setTransform(scale, 0, 0, scale, 0, 0);
      context.globalCompositeOperation = "source-over";
      context.fillStyle = ink;
      context.strokeStyle = ink;
      context.lineJoin = "round";
      context.lineCap = "round";
    }
    for (const plate of [this.blue, this.pink]) {
      plate.pitch = pitch;
      plate.window = part;
    }
  }

  end(): void {
    for (const context of [this.blue.context, this.pink.context, this.key]) context.restore();
  }

  /** Drops everything kept (after a change of size, pitch or ink). */
  forget(): void {
    for (const kept of this.keeping.values()) for (const sheet of [kept.blue, kept.pink]) if (sheet && "close" in sheet) sheet.close();
    this.keeping.clear();
  }

  /**
   * Prints `draw` on the named plates, inside `area`. The first time it is printed on a sheet of its own and kept under
   * `key`; from then on that sheet is laid down instead, so a part that never changes costs one copy a frame.
   * It must be the first thing printed where it lies, and `draw` may print on the named plates only.
   */
  kept(key: string, plates: readonly ("blue" | "pink")[], area: Box, draw: () => void): void {
    const { scale } = this;
    let kept = this.keeping.get(key);
    if (!kept) {
      const x0 = Math.floor(area[0] * scale), y0 = Math.floor(area[1] * scale), w = Math.ceil(area[2] * scale) - x0, h = Math.ceil(area[3] * scale) - y0;
      const made: Kept = { x: x0, y: y0 };
      const live = plates.map((name) => [this[name], this[name].context, this[name].window] as const);
      const sheets = plates.map((name) => {
        const sheet = typeof OffscreenCanvas === "function" ? new OffscreenCanvas(w, h) : Object.assign(document.createElement("canvas"), { width: w, height: h });
        const context = sheet.getContext("2d") as unknown as CanvasRenderingContext2D, plate = this[name];
        context.setTransform(scale, 0, 0, scale, -x0, -y0);
        context.fillStyle = plate.context.fillStyle;
        context.strokeStyle = plate.context.strokeStyle;
        context.lineJoin = "round";
        context.lineCap = "round";
        plate.context = context;
        plate.window = area;
        return sheet;
      });
      draw();
      for (const [plate, context, window] of live) {
        plate.context = context;
        plate.window = window;
      }
      plates.forEach((name, index) => {
        const sheet = sheets[index]!;
        made[name] = "transferToImageBitmap" in sheet ? sheet.transferToImageBitmap() : sheet;
      });
      this.keeping.set(key, (kept = made));
    }
    for (const name of plates) {
      const context = this[name].context, sheet = kept[name];
      if (!sheet) continue;
      context.save();
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.drawImage(sheet, kept.x, kept.y);
      context.restore();
    }
  }

  /** Unprinted paper: knocks the shape out of every plate. */
  paper(path: Path2D): void {
    this.blue.erase(path);
    this.pink.erase(path);
    this.key.globalCompositeOperation = "destination-out";
    this.key.fill(path);
    this.key.globalCompositeOperation = "source-over";
  }

  line(path: Path2D, width: number): void {
    this.key.lineWidth = width;
    this.key.stroke(path);
  }

  ink(path: Path2D): void {
    this.key.fill(path);
  }
}

export interface Scene {
  /** Loop length in seconds. */
  duration: number;
  /** The time of the resting frame (shown under reduced motion and before the loop starts). */
  rest: number;
  draw(print: Print, time: number): void;
  /** What changes on the sheet between two times of the same loop (design units); omit to print the whole sheet every frame. */
  dirty?(from: number, to: number): Box | null;
}
