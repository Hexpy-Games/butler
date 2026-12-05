// Small drawing and timing helpers for the illustration.
import type { Box } from "./engine";

export type Point = readonly [number, number];

export const clamp = (value: number, low = 0, high = 1) => (value < low ? low : value > high ? high : value);
export const mix = (a: number, b: number, t: number) => a + (b - a) * t;
/** Progress of `time` through [start, end], clamped to 0..1. */
export const span = (time: number, start: number, end: number) => clamp((time - start) / (end - start));

/** A cubic-bezier easing (CSS semantics), solved by bisection. */
export function bezier(x1: number, y1: number, x2: number, y2: number): (t: number) => number {
  const at = (a: number, b: number, s: number) => 3 * a * s * (1 - s) * (1 - s) + 3 * b * s * s * (1 - s) + s * s * s;
  return (t) => {
    if (t <= 0) return 0;
    if (t >= 1) return 1;
    let low = 0, high = 1, s = t;
    for (let n = 0; n < 22; n += 1) {
      const x = at(x1, x2, s);
      if (Math.abs(x - t) < 1e-5) break;
      if (x < t) low = s;
      else high = s;
      s = (low + high) / 2;
    }
    return at(y1, y2, s);
  };
}

/** The page's own curve (`--s-ease`): quick off the mark, long settle. */
export const settle = bezier(0.2, 0, 0, 1);
export const inOut = bezier(0.65, 0, 0.35, 1);
/** For a flight: off gently, in a touch past the mark, and back onto it. */
export const glide = bezier(0.5, 0, 0.18, 1.14);
export const lift = bezier(0.3, 0, 0.1, 1);
/** A damped overshoot that lands on 1: for things with a little weight. */
export const spring = (t: number, damping = 6.5, speed = 11) => (t <= 0 ? 0 : t >= 1 ? 1 : 1 - Math.exp(-damping * t) * Math.cos(speed * t) * (1 - t * t * t));

const TAU = Math.PI * 2;

export function poly(points: readonly Point[]): Path2D {
  const path = new Path2D();
  points.forEach(([x, y], index) => (index ? path.lineTo(x, y) : path.moveTo(x, y)));
  path.closePath();
  return path;
}

export function open(points: readonly Point[]): Path2D {
  const path = new Path2D();
  points.forEach(([x, y], index) => (index ? path.lineTo(x, y) : path.moveTo(x, y)));
  return path;
}

/** A polygon with every corner rounded by `radius` (each corner clamped to its shorter side). */
export function round(points: readonly Point[], radius: number | readonly number[]): Path2D {
  const path = new Path2D();
  const count = points.length;
  for (let n = 0; n < count; n += 1) {
    const [px, py] = points[(n + count - 1) % count]!;
    const [x, y] = points[n]!;
    const [nx, ny] = points[(n + 1) % count]!;
    const a = Math.hypot(px - x, py - y), b = Math.hypot(nx - x, ny - y);
    const r = Math.min(typeof radius === "number" ? radius : radius[n] ?? 0, a / 2, b / 2);
    const sx = x + ((px - x) / a) * r, sy = y + ((py - y) / a) * r;
    const ex = x + ((nx - x) / b) * r, ey = y + ((ny - y) / b) * r;
    if (n) path.lineTo(sx, sy);
    else path.moveTo(sx, sy);
    path.quadraticCurveTo(x, y, ex, ey);
  }
  path.closePath();
  return path;
}

export function circle(x: number, y: number, radius: number): Path2D {
  const path = new Path2D();
  path.arc(x, y, Math.max(0, radius), 0, TAU);
  return path;
}

export function box(points: readonly Point[], pad = 0): Box {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const [x, y] of points) {
    if (x < x0) x0 = x;
    if (x > x1) x1 = x;
    if (y < y0) y0 = y;
    if (y > y1) y1 = y;
  }
  return [x0 - pad, y0 - pad, x1 + pad, y1 + pad];
}

/** An isometric projection: x runs down-right, y down-left, z up. */
export function iso(originX: number, originY: number, unit = 1): (x: number, y: number, z: number) => Point {
  const c = 0.8660254 * unit, s = 0.5 * unit;
  return (x, y, z) => [originX + (x - y) * c, originY + (x + y) * s - z * unit];
}
