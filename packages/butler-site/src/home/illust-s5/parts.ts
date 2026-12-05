// The things in the memory picture — the board, a conversation, a node, a link — each
// printed in the two inks. Nothing here moves by itself: the scene says where everything is.
import { box, clamp, poly, round, type Point } from "../illust-shared/draw";
import type { Box, Print } from "../illust-shared/engine";
import { GLYPHS, stamp, type GlyphName } from "./glyphs";
import { COS, D, FACING, H, LEANING, OX, OY, P, Plane, SIN, W, type Frame } from "./world";

const TAU = Math.PI * 2;
const grown = ([x0, y0, x1, y1]: Box, by: number): Box => [x0 - by, y0 - by, x1 + by, y1 + by];
/** Paper back to the board's own coordinates, at the height of its top. */
const onBoard = (px: number, py: number): Point => {
  const sum = (px - OX) / COS, difference = (py + H - OY) / SIN;
  return [(sum - difference) / 2, (sum + difference) / 2];
};

const TOP = [P(0, 0, H), P(W, 0, H), P(W, D, H), P(0, D, H)];
export const BOARD_BOX = grown(box([...TOP, P(-50, D, 0), P(0, D + 46, 0), P(W, D + 46, 0), P(-50, 0, 0), P(-50, D + 46, 0)]), 4);

/** The board the graph is kept over. It never changes: printed once and kept. */
export function board(print: Print): void {
  print.kept("board", ["blue", "pink"], BOARD_BOX, () => {
    // Its shadow on the paper, in the warm ink: dense under the board, breaking up as it falls away.
    const reach = [P(-50, 0, 0), P(W, 0, 0), P(W, D + 46, 0), P(-50, D + 46, 0)];
    print.pink.spray((px, py) => {
      const sum = (px - OX) / COS, difference = (py - OY) / SIN, x = (sum - difference) / 2, y = (sum + difference) / 2;
      return 0.62 * clamp(1 - Math.max(0, -x) / 44) ** 1.5 * clamp(1 - Math.max(0, y - D) / 40) ** 1.5 * clamp((W - 8 - x) / 30) * clamp((y - 8) / 26);
    }, box(reach));
    const foot = [P(0, 0, 0), P(W, 0, 0), P(W, D, 0), P(0, D, 0)];
    const left = [TOP[0]!, TOP[3]!, foot[3]!, foot[0]!], right = [TOP[3]!, TOP[2]!, foot[2]!, foot[3]!];
    print.paper(poly(left));
    print.blue.add(poly(left), 1, box(left));
    print.paper(poly(right));
    print.blue.add(poly(right), 1, box(right));
    print.pink.add(poly(right), 1, box(right));
    print.paper(poly(TOP));
    // Its top: a light tone that thins out towards the viewer, so what floats over it reads clearly.
    print.blue.add(poly(TOP), (px, py) => 0.22 * clamp(1 - onBoard(px, py)[1] / (D * 0.5)) ** 1.5, box(TOP));
    // A margin of bare paper round the field, and the board's edge.
    const field = [P(11, 11, H), P(W - 11, 11, H), P(W - 11, D - 11, H), P(11, D - 11, H)], context = print.blue.context;
    context.save();
    context.globalCompositeOperation = "destination-out";
    context.lineWidth = 2.2;
    context.stroke(round(field, 5));
    context.restore();
    context.lineWidth = 1.6;
    context.stroke(poly(TOP));
  });
}

/** The shadow on the board of a node floating over it: `at` is in board coordinates. */
export function shade(print: Print, at: Point, radius: number): void {
  if (radius < 0.8) return;
  const path = new Path2D(), [px, py] = P(at[0], at[1], H);
  path.ellipse(px, py, radius * 1.27, radius * 0.62, 0, 0, TAU);
  const context = print.pink.context;
  context.save();
  context.clip(poly(TOP));
  context.fill(path);
  context.restore();
}

/** The shadow of a link: a line on the board between the shadows of its ends, as far as the link is drawn. */
export function shadeLink(print: Print, from: Point, to: Point, drawn: number): void {
  if (drawn <= 0.01) return;
  const a = P(from[0], from[1], H), b = P(to[0], to[1], H), context = print.pink.context;
  context.save();
  context.clip(poly(TOP));
  context.lineWidth = 2;
  context.beginPath();
  context.moveTo(a[0], a[1]);
  context.lineTo(a[0] + (b[0] - a[0]) * drawn, a[1] + (b[1] - a[1]) * drawn);
  context.stroke();
  context.restore();
}

// A conversation: a speech bubble standing over the back of the board, with what was said in it.
export const TALK = new Plane(40);
const BX = 36, BU = 46, BW = 150, BH = 92, SEED = 11;
/** The tip of the bubble's tail: it grows out of this point and goes back into it. */
const TIP: Point = [BX + 4, BU - 20];
export const BUBBLE_BOX = grown(box([...TALK.rect(BX - 6, BU - 24, BX + BW + 4, BU + BH + 4), P(BX - 10, TALK.depth + 30, H), P(BX + BW + 10, TALK.depth + 30, H)]), 5);
/** The middle of the bubble's top edge, where 버틀러 sits. */
export const BUBBLE_TOP = TALK.at(BX + BW / 2, BU + BH);

export type Said = readonly (number | "seed")[];

/** Where each seed of a conversation sits in the bubble (plane coordinates): the words run in rows. */
export function seats(rows: readonly Said[]): Point[] {
  const out: Point[] = [];
  rows.forEach((row, index) => {
    let x = BX + 16;
    for (const item of row) {
      if (item === "seed") out.push([x + SEED, BU + BH - 21 - index * 25]);
      x += (item === "seed" ? SEED * 2 : item) + 7;
    }
  });
  return out;
}

/** A seed's place on the paper; while the bubble is growing or going (`size` under 1) it keeps its place in it. */
export const seat = ([x, u]: Point, size = 1): Point => TALK.at(TIP[0] + (x - TIP[0]) * size, TIP[1] + (u - TIP[1]) * size);
/** The place on the board (its own x, y) under a seed in the bubble. */
export const seatFloor = ([x, u]: Point): Point => [x, TALK.depth - u * 0.2];

/** The bubble at `size` (0 gone, 1 full); it leaves a shadow on the board where it stands. */
export function bubble(print: Print, rows: readonly Said[], size: number): void {
  if (size <= 0.02) return;
  const at = (x: number, u: number): Point => TALK.at(TIP[0] + (x - TIP[0]) * size, TIP[1] + (u - TIP[1]) * size);
  const x1 = BX + BW, u1 = BU + BH;
  const points = [at(BX, u1), at(x1, u1), at(x1, BU), at(BX + 44, BU), at(TIP[0], TIP[1]), at(BX + 18, BU), at(BX, BU)];
  const path = round(points, [13, 13, 13, 0, 1.5, 0, 0].map((radius) => radius * size));
  // Its shadow: a strip on the board under where it stands.
  const from = TIP[0] + 8, to = TIP[0] + (BW - 2) * size, depth = TALK.depth - (BU - 20) * 0.2, strip = [P(from, depth - 3.5, H), P(to, depth - 3.5, H), P(to, depth + 3.5, H), P(from, depth + 3.5, H)];
  print.pink.context.fill(round(strip, 3));
  print.paper(path);
  const context = print.blue.context;
  context.save();
  context.clip(path);
  rows.forEach((row, index) => {
    let x = BX + 16;
    const u = BU + BH - 21 - index * 25;
    for (const item of row) {
      if (item !== "seed") {
        const bar = [at(x, u - 3.6), at(x + item, u - 3.6), at(x + item, u + 3.6), at(x, u + 3.6)];
        print.blue.add(round(bar, 3.2 * size), 1, box(bar));
      }
      x += (item === "seed" ? SEED * 2 : item) + 7;
    }
  });
  context.restore();
  context.lineWidth = 1.9;
  context.stroke(path);
}

export interface Token {
  at: Point;
  radius: number;
  /** A thing or a person (blue, the glyph left as paper), or something said about them (pink, the glyph in blue). */
  kind: "entity" | "claim";
  glyph: GlyphName;
  frame?: Frame;
  /** Entity: the second ink, laid when it comes up again in a later conversation (0..1). */
  again?: number;
  /** How far off its mark the second ink still is. */
  off?: Point;
  /** Claim: 1 once a newer one has replaced it — it stays, as an outline. */
  past?: number;
  /** Bare paper kept clear around it. */
  halo?: number;
}

function ring(at: Point, radius: number, frame: Frame): Path2D {
  const path = new Path2D(), circle = new Path2D();
  circle.arc(0, 0, Math.max(0, radius), 0, TAU);
  path.addPath(circle, new DOMMatrix([frame[0], frame[1], frame[2], frame[3], at[0], at[1]]));
  return path;
}

/** A node of the graph, or a seed still in the conversation. */
export function token(print: Print, { at, radius, kind, glyph, frame = FACING, again = 0, off = [0, 0], past = 0, halo = 2.6 }: Token): void {
  if (radius < 0.6) return;
  const { blue, pink } = print, reach = radius * 1.2 + halo + 3, area: Box = [at[0] - reach, at[1] - reach, at[0] + reach, at[1] + reach];
  const disc = ring(at, radius, frame), sign = GLYPHS[glyph];
  const unit = new DOMMatrix([frame[0] * radius, frame[1] * radius, frame[2] * radius, frame[3] * radius, at[0], at[1]]);
  if (halo > 0) for (const plate of [blue, pink]) plate.erase(ring(at, radius + halo, frame));
  if (kind === "entity") {
    blue.add(disc, 1, area);
    stamp(blue.context, sign, unit, true);
    if (again > 0.01) {
      const moved = unit.translate(0, 0);
      moved.e += off[0];
      moved.f += off[1];
      pink.add(ring([at[0] + off[0], at[1] + off[1]], radius, frame), again, area);
      stamp(pink.context, sign, moved, true);
    }
    return;
  }
  pink.add(disc, 1 - past, area);
  if (past > 0.01) {
    pink.context.lineWidth = 1.9;
    pink.context.stroke(ring(at, radius - 0.95, frame));
  }
  stamp(past > 0.5 ? pink.context : blue.context, sign, unit.scale(0.94), false);
}

export interface Link {
  from: Point;
  to: Point;
  /** Radii of the nodes at its ends: the line stops short of both. */
  clear: readonly [number, number];
  /** How much of it is drawn, from `from` (0..1). */
  drawn: number;
  /** A "this replaced that" link is dotted. */
  dotted?: boolean;
}

/** A relation, drawn from one node towards the other; the head shows which way it points. */
export function link(print: Print, { from, to, clear, drawn, dotted = false }: Link): void {
  if (drawn <= 0.01) return;
  const length = Math.hypot(to[0] - from[0], to[1] - from[1]), ux = (to[0] - from[0]) / length, uy = (to[1] - from[1]) / length;
  const start = clear[0] + 3.4, end = length - clear[1] - 4.2;
  if (end - start < 4) return;
  const reach = start + (end - start) * drawn, head = clamp((drawn - 0.72) / 0.28) * 4.7, context = print.blue.context;
  const tip: Point = [from[0] + ux * reach, from[1] + uy * reach];
  context.save();
  context.lineWidth = dotted ? 2.3 : 2.1;
  if (dotted) context.setLineDash([0.1, 5.2]);
  context.beginPath();
  context.moveTo(from[0] + ux * start, from[1] + uy * start);
  context.lineTo(tip[0] - ux * head * 0.8, tip[1] - uy * head * 0.8);
  context.stroke();
  context.restore();
  if (head < 0.6) return;
  context.beginPath();
  context.moveTo(tip[0], tip[1]);
  context.lineTo(tip[0] - ux * head * 1.5 - uy * head * 0.82, tip[1] - uy * head * 1.5 + ux * head * 0.82);
  context.lineTo(tip[0] - ux * head * 1.5 + uy * head * 0.82, tip[1] - uy * head * 1.5 - ux * head * 0.82);
  context.closePath();
  context.fill();
}

export { LEANING };
