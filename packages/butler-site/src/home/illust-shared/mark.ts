// The 버틀러 mark (a bow tie in a ring), from the page's own SVG (viewBox 1200).
import type { Print } from "./engine";

const BOW = [[600, 600], [328, 478], [328, 722]] as const;
/** How far the wing's outer arc (radius 298) bows out past its chord, as a quadratic control offset. */
const BULGE = 52;

/** One wing of the bow in mark units, centred on the knot: `fold` 1 is flat, 0 is edge-on. */
function wing(side: 1 | -1, fold: number): Path2D {
  const path = new Path2D();
  const x = (600 - BOW[1][0]) * fold * -side, top = BOW[1][1] - 600, bottom = BOW[2][1] - 600;
  path.moveTo(0, 0);
  path.lineTo(x, top);
  // The wing's outer edge is an arc of the ring's family; folded, it flattens with the wing.
  path.quadraticCurveTo(x - side * BULGE * fold, 0, x, bottom);
  path.closePath();
  return path;
}

export interface MarkPose {
  x: number;
  y: number;
  /** Outer diameter of the ring in design units. */
  size: number;
  /** 1 flat (the mark as printed), towards 0 the wings fold up. */
  fold?: number;
  tilt?: number;
  ring?: number;
  /** Width of the sliver of paper kept clear around the bow (design units); 0 prints it straight onto the inks. */
  halo?: number;
  /** A 2×2 frame to draw the bow in (a, b, c, d as in a CSS matrix): how it lies on a surface. Identity when flying free. */
  lie?: readonly [number, number, number, number];
}

/** Prints the mark on the key plate. */
export function mark(print: Print, { x, y, size, fold = 1, tilt = 0, ring = 1 }: MarkPose): void {
  const context = print.key;
  const unit = size / (2 * 472);
  context.save();
  context.translate(x, y);
  context.rotate(tilt);
  context.scale(unit, unit);
  context.lineWidth = 62;
  for (const side of [1, -1] as const) {
    const path = wing(side, fold);
    context.fill(path);
    context.stroke(path);
  }
  if (ring > 0) {
    context.lineWidth = 104 * ring;
    context.beginPath();
    context.arc(0, 0, 420, 0, Math.PI * 2);
    context.stroke();
  }
  context.restore();
}

/** The bow tie alone (no ring), with a sliver of paper around it so it stays clear of the inks under it. */
export function bow(print: Print, { x, y, size, fold = 1, tilt = 0, halo = 5, lie = [1, 0, 0, 1] }: MarkPose): void {
  const context = print.key;
  const unit = size / 596;
  const matrix = new DOMMatrix([lie[0], lie[1], lie[2], lie[3], x, y]).rotateSelf((tilt * 180) / Math.PI).scaleSelf(unit, unit);
  for (const side of halo > 0.05 ? ([1, -1] as const) : []) {
    const path = new Path2D();
    path.addPath(wing(side, fold), matrix);
    for (const plate of [print.blue, print.pink]) {
      plate.context.save();
      plate.context.globalCompositeOperation = "destination-out";
      plate.context.lineWidth = 62 * unit + halo;
      plate.context.lineJoin = "round";
      plate.context.stroke(path);
      plate.context.fill(path);
      plate.context.restore();
    }
  }
  context.save();
  context.transform(lie[0], lie[1], lie[2], lie[3], x, y);
  context.rotate(tilt);
  context.scale(unit, unit);
  context.lineWidth = 62;
  for (const side of [1, -1] as const) {
    const path = wing(side, fold);
    context.fill(path);
    context.stroke(path);
  }
  context.restore();
}
