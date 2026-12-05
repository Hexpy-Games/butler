// The space the memory picture is drawn in. The same kind of view as section 1's
// computer, turned the other way: x runs up to the right, y (towards the viewer) down to the right, z up.
import type { Point } from "../illust-shared/draw";

export const COS = 0.899, SIN = 0.438, OX = 86, OY = 300;
export const P = (x: number, y: number, z: number): Point => [OX + (x + y) * COS, OY + (y - x) * SIN - z];
/** The board the graph is kept over: its sides and its thickness. */
export const W = 236, D = 236, H = 18;

const LEAN_SIN = Math.sin(0.2), LEAN_COS = Math.cos(0.2);
/** How a flat shape lies on a leaning plane (a 2×2 frame: a, b, c, d as in a CSS matrix). */
export const LEANING = [COS, -SIN, LEAN_SIN * COS, LEAN_SIN * SIN + LEAN_COS] as const;
export const FACING = [1, 0, 0, 1] as const;
export type Frame = readonly [number, number, number, number];

/** A plane standing on the board along the line y = `depth` and leaning back: `x` across, `u` up. */
export class Plane {
  constructor(readonly depth: number) {}
  at = (x: number, u: number): Point => P(x, this.depth - u * LEAN_SIN, H + u * LEAN_COS);
  rect(x0: number, u0: number, x1: number, u1: number): Point[] {
    return [this.at(x0, u0), this.at(x1, u0), this.at(x1, u1), this.at(x0, u1)];
  }
}

/** The place on the board (in its own x, y) that the point `at` of the paper hangs over when it floats `height` above it. */
export function under(at: Point, height: number): Point {
  const sum = (at[0] - OX) / COS, difference = (at[1] + H + height - OY) / SIN;
  return [(sum - difference) / 2, (sum + difference) / 2];
}
