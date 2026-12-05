// "한 조각씩" — 버틀러's memory of me, built a piece at a time. A conversation comes up
// over the board; 버틀러 (the bow tie) takes out of it what is worth keeping and sets each piece in the graph, and
// the links draw themselves. Three conversations, then it sits on the last one. Rest is time 0: the finished graph.
// Nothing that stands still ever moves: a node only stirs when a neighbour lands beside it, and then it settles.
import { bezier, clamp, glide, inOut, mix, settle, span, spring, type Point } from "../illust-shared/draw";
import type { Print, Scene } from "../illust-shared/engine";
import { bow } from "../illust-shared/mark";
import { BUBBLE_TOP, LEANING, board, bubble, link, seat, seatFloor, shade, shadeLink, token } from "./parts";
import { ASIDE, COMES, DURATION, GOES, GROW, HOLD, LAST, LINKS, NODES, REPLACED, SEATS, SHRINK, TALKS, TRIPS, landed, returns, type NodeName, type Trip } from "./story";
import { FACING, under, type Frame } from "./world";

const outExpo = bezier(0.22, 1, 0.36, 1), easeIn = bezier(0.5, 0, 0.9, 0.4);
const NAMES = Object.keys(NODES) as NodeName[];
/** The order the graph is let go in: last in, first out. */
const ORDER = [...NAMES].sort((a, b) => landed(b) - landed(a));
const LET_GO = HOLD + 0.05, SEED = 11;
/** How far off its mark the second ink lands on a node that comes up again. */
const OFF_MARK: Point = [2.6, -1.9];

const add = (a: Point, b: Point): Point => [a[0] + b[0], a[1] + b[1]];
const between = (a: Point, b: Point, t: number): Point => [mix(a[0], b[0], t), mix(a[1], b[1], t)];
const frameBetween = (a: Frame, b: Frame, t: number): Frame => [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t), mix(a[3], b[3], t)];

/** Which conversation's bubble is up, and how much of it. */
function talking(time: number): { talk: number; size: number } {
  if (time < COMES[0]!) return { talk: TALKS.length - 1, size: 1 - easeIn(span(time, LET_GO + 0.1, LET_GO + 0.1 + SHRINK)) };
  let talk = 0;
  while (talk + 1 < COMES.length && time >= COMES[talk + 1]!) talk += 1;
  const gone = talk + 1 < TALKS.length ? easeIn(span(time, GOES[talk]!, GOES[talk]! + SHRINK)) : 0;
  return { talk, size: spring(span(time, COMES[talk]!, COMES[talk]! + GROW), 8, 10) * (1 - gone) };
}

/** A node that has just been set down swells a little and settles; one that is let go shrinks away. */
function presence(name: NodeName, time: number): number {
  if (time < COMES[0]!) return 1 - easeIn(span(time, LET_GO + 0.1 + ORDER.indexOf(name) * 0.05, LET_GO + 0.36 + ORDER.indexOf(name) * 0.05));
  const since = time - landed(name);
  if (since < 0) return 0;
  return 1 + 0.15 * Math.exp(-7 * since) * Math.sin(15 * since) * clamp((0.8 - since) / 0.2);
}

/** Where a node is: its own place, stirred for a moment by a neighbour landing beside it. */
function placed(name: NodeName, time: number): Point {
  let at: Point = NODES[name].at;
  if (name === "liked") at = time < COMES[0]! ? ASIDE : between(NODES.liked.at, ASIDE, settle(span(time, REPLACED - 0.14, REPLACED + 0.5)));
  if (time < COMES[0]!) return at;
  let dx = 0, dy = 0;
  for (const [from, to] of LINKS) {
    const other = from === name ? to : to === name ? from : null;
    if (!other) continue;
    for (const when of [landed(other), returns(other)?.land ?? -1]) {
      const since = time - when;
      if (since <= 0 || since > 0.8 || when <= landed(name)) continue;
      const away = NODES[other].at, length = Math.hypot(at[0] - away[0], at[1] - away[1]) || 1;
      const push = 3.2 * Math.exp(-6 * since) * Math.sin(14 * since) * clamp((0.8 - since) / 0.2);
      dx += ((at[0] - away[0]) / length) * push;
      dy += ((at[1] - away[1]) / length) * push;
    }
  }
  return [at[0] + dx, at[1] + dy];
}

/** How much of a link is drawn. Links start when both their ends are in, one after the other. */
function drawn(index: number, time: number): number {
  const [from, to] = LINKS[index]!, old = from === "liked";
  if (time < COMES[0]!) return old ? 0 : 1 - inOut(span(time, LET_GO + index * 0.012, LET_GO + 0.2 + index * 0.012));
  const both = Math.max(landed(from), landed(to)), rank = LINKS.slice(0, index).filter(([a, b]) => Math.max(landed(a), landed(b)) === both).length;
  const start = both + 0.16 + rank * 0.09;
  return outExpo(span(time, start, start + 0.42)) * (old ? 1 - inOut(span(time, REPLACED - 0.5, REPLACED - 0.24)) : 1);
}

/** A piece on its way from the conversation to the graph. */
function carried(trip: Trip, time: number): { at: Point; radius: number; frame: Frame } {
  const from = seat(SEATS[trip.talk]![trip.seed]!), node = NODES[trip.node];
  const lift = inOut(span(time, trip.picked, trip.lifted)), go = glide(span(time, trip.lifted, trip.land)), turn = clamp(span(time, trip.picked, trip.land) * 1.9);
  const at = between(add(from, [0, -7 * lift]), node.at, go);
  return { at: [at[0], at[1] - Math.sin(clamp(go) * Math.PI) * 26], radius: mix(SEED * (1 + 0.12 * lift), node.radius, clamp(go)), frame: frameBetween(LEANING, FACING, inOut(turn)) };
}

const PERCH = add(BUBBLE_TOP, [0, -10]), HOVER = add(BUBBLE_TOP, [-6, -36]);
const over = (at: Point, radius: number): Point => [at[0], at[1] - radius - 15];

/** Where 버틀러 is at `time`, how hard it is flapping (0 at rest, 1 in full flight), and how far from its seat. */
export function butler(time: number): { at: Point; flap: number; away: number } {
  if (time < TRIPS[0]!.start) {
    const go = inOut(span(time, HOLD - 0.1, HOLD + 0.32));
    return { at: between(PERCH, HOVER, go), flap: 0.42 * go, away: go };
  }
  let index = 0;
  while (index + 1 < TRIPS.length && time >= TRIPS[index + 1]!.start) index += 1;
  const trip = TRIPS[index]!, before = TRIPS[index - 1], above = over(seat(SEATS[trip.talk]![trip.seed]!), SEED);
  if (time < trip.picked) {
    const go = glide(span(time, trip.start, trip.picked)), from = before && before.talk === trip.talk ? over(NODES[before.node].at, NODES[before.node].radius) : HOVER;
    return { at: add(between(from, above, go), [0, -Math.sin(clamp(go) * Math.PI) * 16]), flap: 0.42 + 0.3 * Math.sin(clamp(go) * Math.PI), away: 1 };
  }
  if (time < trip.land) {
    const piece = carried(trip, time), dip = Math.sin(span(time, trip.picked, trip.lifted) * Math.PI) * 3;
    return { at: add(over(piece.at, piece.radius), [0, time < trip.lifted ? dip : 0]), flap: 0.72, away: 1 };
  }
  const from = over(NODES[trip.node].at, NODES[trip.node].radius), next = TRIPS[index + 1];
  if (next && next.talk === trip.talk) return { at: from, flap: 0.6, away: 1 };
  // The conversation is done: back over the bubble, or, after the last one, onto it.
  const home = trip === LAST, go = inOut(span(time, trip.land + 0.08, trip.land + (home ? 0.74 : 0.5)));
  return { at: add(between(from, home ? PERCH : HOVER, go), [0, -Math.sin(go * Math.PI) * 22]), flap: home ? 0.72 * (1 - go) : mix(0.72, 0.42, go), away: home ? 1 - go : 1 };
}

export const scene: Scene = {
  duration: DURATION,
  rest: 0,
  draw(print: Print, time: number) {
    board(print);
    const { talk, size } = talking(time), flying = TRIPS.find((trip) => time >= trip.picked && time < trip.land);
    bubble(print, TALKS[talk]!.rows, size);
    // What is still in the conversation, and the faint mark where a piece was taken from.
    if (size > 0.12) {
      TALKS[talk]!.takes.forEach((name, seed) => {
        const trip = TRIPS.find((one) => one.talk === talk && one.seed === seed)!, node = NODES[name], at = seat(SEATS[talk]![seed]!, size);
        if (time >= COMES[0]! && time < trip.picked) token(print, { at, radius: SEED * size, kind: node.kind, glyph: node.glyph, frame: LEANING, halo: 0 });
        else print[node.kind === "entity" ? "blue" : "pink"].add(ringOf(at, SEED * size), 0.3, [at[0] - 14, at[1] - 14, at[0] + 14, at[1] + 14]);
      });
    }
    const shown = NAMES.map((name) => ({ name, node: NODES[name], at: placed(name, time), size: presence(name, time) })).filter((one) => one.size > 0.02);
    // The graph floats over the board and its shadow lies on it: every node, every link.
    const floor = (name: NodeName) => under(placed(name, time), NODES[name].height);
    const replaced = time < COMES[0]! ? 1 - inOut(span(time, LET_GO, LET_GO + 0.2)) : outExpo(span(time, REPLACED + 0.5, REPLACED + 0.9));
    const lines = LINKS.map(([from, to], index) => ({ from, to, amount: drawn(index, time), dotted: false }));
    lines.forEach(({ from, to, amount }) => shadeLink(print, floor(from), floor(to), amount));
    for (const { name, node, size: scale } of shown) shade(print, floor(name), node.radius * 0.86 * clamp(scale) * (1 - node.height / 420));
    // "This replaced that": a dotted link from the new statement to the one it took the place of.
    for (const { from, to, amount, dotted } of [...lines, { from: "likes" as const, to: "liked" as const, amount: replaced, dotted: true }]) {
      if (amount > 0.01) link(print, { from: placed(from, time), to: placed(to, time), clear: [NODES[from].radius, NODES[to].radius], drawn: amount, dotted });
    }
    for (const { name, node, at, size: scale } of shown) {
      const again = returns(name), came = again ? (time < COMES[0]! ? 1 : time - again.land) : -1;
      token(print, {
        at,
        radius: node.radius * scale * (again && came > 0 && came < 0.8 ? 1 + 0.13 * Math.exp(-7 * came) * Math.sin(15 * came) : 1),
        kind: node.kind,
        glyph: node.glyph,
        again: came > 0 ? clamp(came / 0.3) : 0,
        off: came > 0 && came < 0.7 ? [OFF_MARK[0] * (1 - settle(came / 0.7)), OFF_MARK[1] * (1 - settle(came / 0.7))] : [0, 0],
        past: name === "liked" ? (time < COMES[0]! ? 1 : span(time, REPLACED - 0.04, REPLACED + 0.3)) : 0,
      });
    }
    if (flying) {
      const piece = carried(flying, time), node = NODES[flying.node], go = clamp(glide(span(time, flying.lifted, flying.land)));
      shade(print, between(seatFloor(SEATS[flying.talk]![flying.seed]!), under(node.at, node.height), go), piece.radius * 0.86 * span(time, flying.picked, flying.lifted + 0.1));
      token(print, { ...piece, kind: node.kind, glyph: node.glyph, halo: 2.6 * clamp(span(time, flying.picked, flying.lifted)) });
    }
    const now = butler(time), next = butler(time + 0.03);
    const beat = Math.sin(time * 34), idle = (1 - now.away) * (0.5 - 0.5 * Math.cos((time / 3) * Math.PI * 2));
    bow(print, {
      x: now.at[0],
      y: now.at[1] - now.flap * 3.2 * Math.cos(time * 34) - 1.4 * idle,
      size: 42,
      fold: 1 - now.flap * 0.68 * (0.5 - 0.5 * beat) - 0.08 * idle,
      tilt: clamp((next.at[0] - now.at[0]) * 0.07, -0.3, 0.3),
      halo: 4.4,
    });
  },
};

function ringOf(at: Point, radius: number): Path2D {
  const path = new Path2D(), circle = new Path2D();
  circle.arc(0, 0, Math.max(0, radius), 0, Math.PI * 2);
  path.addPath(circle, new DOMMatrix([LEANING[0], LEANING[1], LEANING[2], LEANING[3], at[0], at[1]]));
  return path;
}
