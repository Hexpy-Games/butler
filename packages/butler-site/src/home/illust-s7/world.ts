// The space the vault picture is drawn in. The same view as section 5's board:
// x runs up to the right, y (towards the viewer) down to the right, z up.
import type { Point } from "../illust-shared/draw";

export const COS = 0.9, SIN = 0.44, OX = 66, OY = 270;
export const P = (x: number, y: number, z: number): Point => [OX + (x + y) * COS, OY + (y - x) * SIN - z];
/** The slab everything stands on (my computer): its sides and its thickness. */
export const W = 250, D = 250, H = 30;

/** How a flat shape lies in the picture (a 2×2 frame: a, b, c, d as in a CSS matrix). */
export type Frame = readonly [number, number, number, number];
/** On the floor: u along x, v along y. */
export const FLOOR: Frame = [COS, -SIN, COS, SIN];
/** On a wall that faces the viewer's left (x constant): u along y, v down. */
export const WALL_X: Frame = [COS, SIN, 0, 1];
/** On a wall that faces the viewer's right (y constant): u along x, v down. */
export const WALL_Y: Frame = [COS, -SIN, 0, 1];
export const FACING: Frame = [1, 0, 0, 1];

/** Paper back to the slab's own x, y, at height `z`. */
export function onFloor(px: number, py: number, z = H): Point {
  const sum = (px - OX) / COS, difference = (py + z - OY) / SIN;
  return [(sum - difference) / 2, (sum + difference) / 2];
}

/** A shape drawn in a frame's own units, laid in the picture at `at`. */
export function placed(path: Path2D, frame: Frame, at: Point, scale = 1): Path2D {
  const out = new Path2D();
  out.addPath(path, new DOMMatrix([frame[0] * scale, frame[1] * scale, frame[2] * scale, frame[3] * scale, at[0], at[1]]));
  return out;
}

export const frameBetween = (a: Frame, b: Frame, t: number): Frame => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t];
