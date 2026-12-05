// "제자리에서" — my computer is where my files stand. 버틀러 (the bow tie) flies out of
// the screen, a sheet comes up out of its own slot, 버틀러 prints the work onto it in two passes (blue, then pink),
// rides it back down into the slot, and goes on to the next. Three sheets, then home. 12 s loop; rest is time 0.
// Nothing that stands still ever moves: the computer, the tray and the sheets at rest are printed the same every frame.
import { box, clamp, glide, inOut, mix, open, poly, round, settle, span, spring, type Point } from "../illust-shared/draw";
import type { Box, Print, Scene, Tone } from "../illust-shared/engine";
import { bow } from "../illust-shared/mark";

// A dimetric view: x runs down-right, y (depth, towards the viewer) down-left, z up.
const UNIT = 0.92, COS = 0.9397 * UNIT, SIN = 0.342 * UNIT, OX = 232, OY = 230;
const P = (x: number, y: number, z: number): Point => [OX + (x - y) * COS, OY + (x + y) * SIN - z * UNIT];
const W = 262, D = 168, H = 13, LID = 186;
/** The lid leans back; everything that stands in the computer leans with it. */
const LEAN_SIN = Math.sin(0.2), LEAN_COS = Math.cos(0.2);

/** A leaning plane standing on the line y = `depth`, raised by `raise` along itself: `x` across, `u` up. */
class Plane {
  constructor(private readonly depth: number, private readonly raise = 0) {}
  at = (x: number, u: number): Point => P(x, this.depth - (u + this.raise) * LEAN_SIN, H + (u + this.raise) * LEAN_COS);
  /** Paper coordinates back to the plane's own. */
  from(px: number, py: number): Point {
    const a = (px - OX) / COS, b = (py - OY) / UNIT, s = SIN / UNIT;
    const u = ((a + 2 * this.depth) * s - H - b) / (2 * s * LEAN_SIN + LEAN_COS);
    return [a + this.depth - u * LEAN_SIN, u - this.raise];
  }
  rect(x0: number, u0: number, x1: number, u1: number): Point[] {
    return [this.at(x0, u0), this.at(x1, u0), this.at(x1, u1), this.at(x0, u1)];
  }
  disc(x: number, u: number, radius: number): Point[] {
    const points: Point[] = [];
    for (let n = 0; n < 28; n += 1) points.push(this.at(x + Math.cos((n / 28) * 6.2832) * radius, u + Math.sin((n / 28) * 6.2832) * radius));
    return points;
  }
}

interface Card {
  depth: number;
  x0: number;
  /** Top edge at rest, above the deck. */
  top: number;
  blue: number;
  pink: number;
  /** Dividers carry a tab: its left edge. */
  tab?: number;
  /** Sheets carry work: which turn is theirs. */
  turn?: number;
}

const CARDS: Card[] = [
  { depth: 34, x0: 14, top: 100, blue: 1, pink: 1, tab: 38 },
  { depth: 47, x0: 34, top: 90, blue: 0, pink: 0, turn: 2 },
  { depth: 60, x0: 14, top: 78, blue: 0, pink: 1, tab: 122 },
  { depth: 73, x0: 20, top: 68, blue: 0, pink: 0, turn: 0 },
  { depth: 86, x0: 14, top: 56, blue: 1, pink: 0, tab: 178 },
  { depth: 99, x0: 38, top: 46, blue: 0, pink: 0, turn: 1 },
  { depth: 112, x0: 14, top: 34, blue: 1, pink: 1, tab: 76 },
  { depth: 125, x0: 14, top: 20, blue: 0, pink: 1, tab: 186 },
];
const DIVIDER = 234, SHEET_W = 196, SHEET_H = 100;
/** How far a sheet comes up out of its slot. */
const RISE = 86;
/** When each turn starts and how long one takes; then the flight home. */
const TURNS = [0.9, 4.0, 7.1], TURN = 3.1, HOME = 10.2, LANDED = 11.05;
// Within a turn: the sheet comes up, the blue pass, the pink pass back, 버틀러 sits on it, it goes down.
/** How long the tray rings after a sheet leaves its slot or lands back in it. */
const JOLT = 0.7;
const UP = [0.2, 1.0], BLUE = [0.86, 1.62], PINK = [1.72, 2.32], SIT = 2.6, DOWN = [2.62, 3.04];

const turnAt = (time: number) => TURNS.findIndex((start) => time >= start && time < start + TURN);
/** How far out of its slot a sheet is (0..1) at `local` seconds into its turn. */
const raised = (local: number) => spring(span(local, UP[0]!, UP[1]!), 5.2, 9.5) * (1 - span(local, DOWN[0]!, DOWN[1]!) ** 2.2) - 0.05 * Math.sin(Math.PI * span(local, UP[0]! - 0.16, UP[0]! + 0.02));
const sheetPlane = (card: Card, local: number) => new Plane(card.depth, card.top - SHEET_H + (local >= 0 ? raised(local) * RISE : 0));

/** Where the front of a pass is across the sheet: the blue pass runs left to right, the pink pass comes back. */
const frontAt = (x0: number, front: number, back: boolean) => (back ? mix(x0 + SHEET_W + 44, x0 - 10, front) : mix(x0 - 44, x0 + SHEET_W + 10, front));

/** A tone that develops behind the front: dots swell from nothing up to the full tone. */
function developed(plane: Plane, x0: number, tone: number, front: number, back: boolean): Tone {
  if (front >= 1) return tone;
  const edge = frontAt(x0, front, back);
  return (px, py) => tone * clamp(((back ? 1 : -1) * (plane.from(px, py)[0] - edge)) / 40);
}

interface Pass {
  print: Print;
  plane: Plane;
  x0: number;
  /** 0..1: the blue pass across the sheet, then the pink pass back. */
  blue: number;
  pink: number;
}

function lay(pass: Pass, plate: "blue" | "pink", points: Point[], tone = 1) {
  const front = pass[plate];
  if (front > 0) pass.print[plate].add(poly(points), developed(pass.plane, pass.x0, tone, front, plate === "pink"), box(points));
}

/** A solid line, drawn as far as the front has come. */
function trace(pass: Pass, plate: "blue" | "pink", points: Point[], width: number) {
  const front = pass[plate], back = plate === "pink", context = pass.print[plate].context;
  if (front <= 0) return;
  const edge = frontAt(pass.x0, front, back) + (back ? 20 : -20);
  context.save();
  if (front < 1) context.clip(poly(back ? pass.plane.rect(edge, -30, pass.x0 + SHEET_W + 80, SHEET_H + 30) : pass.plane.rect(pass.x0 - 80, -30, edge, SHEET_H + 30)));
  context.lineWidth = width;
  context.stroke(open(points.map(([x, u]) => pass.plane.at(x, u))));
  context.restore();
}

function writing(pass: Pass) {
  const { plane, x0 } = pass, left = x0 + 16, right = x0 + SHEET_W - 16;
  lay(pass, "pink", plane.rect(left - 5, 41.5, left + 112, 58.5));
  lay(pass, "blue", plane.rect(left, 70, left + 70, 80.5));
  [right - 34, right - 8, right - 22, left + 84].forEach((end, row) => lay(pass, "blue", plane.rect(left, 59.5 - row * 13, end, 65.5 - row * 13)));
  lay(pass, "pink", plane.disc(right - 12, 69, 10.5));
}

function chart(pass: Pass) {
  const { plane, x0 } = pass, left = x0 + 20, floor = 19;
  lay(pass, "blue", plane.rect(left, floor - 3, x0 + SHEET_W - 20, floor));
  [20, 33, 26, 42, 36].forEach((height, column) => {
    const x = left + 10 + column * 30;
    lay(pass, "blue", plane.rect(x, floor, x + 18, floor + height));
  });
  // The trend, in pink over the blue bars, and where it is heading.
  trace(pass, "pink", [[left + 4, 42], [left + 49, 57], [left + 79, 50], [left + 142, 72]], 4.6);
  lay(pass, "pink", plane.disc(left + 144, 73, 8));
}

function picture(pass: Pass) {
  const { print, plane, x0 } = pass, left = x0 + 13, right = x0 + SHEET_W - 13, frame = plane.rect(left, 16, right, 82);
  const sky = developed(plane, x0, 1, pass.blue, false), haze = developed(plane, x0, 1, pass.pink, true);
  if (pass.blue > 0) print.blue.add(poly(frame), (px, py) => (typeof sky === "number" ? 1 : sky(px, py)) * clamp(0.02 + (plane.from(px, py)[1] - 44) / 105), box(frame));
  if (pass.pink > 0) {
    const sun = plane.disc(left + 108, mix(24, 57, settle(pass.pink)), 21);
    print.pink.add(poly(sun), 1, box(sun));
    print.pink.add(poly(frame), (px, py) => (typeof haze === "number" ? 1 : haze(px, py)) * clamp(0.46 - (plane.from(px, py)[1] - 16) / 64), box(frame));
  }
  const far = [plane.at(left, 16), plane.at(left, 36), plane.at(left + 36, 52), plane.at(left + 82, 28), plane.at(left + 116, 16)];
  const near = [plane.at(left + 38, 16), plane.at(left + 94, 32), plane.at(left + 130, 48), plane.at(right, 28), plane.at(right, 16)];
  if (pass.blue <= 0) return;
  // The hills stand in front of the sun: the pink is knocked out under them.
  print.pink.erase(poly(far));
  print.pink.erase(poly(near));
  lay(pass, "blue", far, 0.6);
  print.blue.erase(poly(near));
  lay(pass, "blue", near);
}

const WORKS = [writing, chart, picture];
/** How far off its mark each ink lands on the sheet being printed (blue, pink), in design units. */
const OFF_MARK = [[-1.1, 0.8], [1.5, -1.1]] as const;

function body(print: Print) {
  // Its shadow on the paper, in the warm ink: dense where the computer meets the paper, breaking up as it falls away.
  const reach = [P(0, 0, 0), P(W + 84, 0, 0), P(W + 84, D + 40, 0), P(0, D + 40, 0)];
  print.pink.spray((px, py) => {
    const a = (px - OX) / COS, b = (py - OY) / SIN, x = (a + b) / 2, y = (b - a) / 2;
    return 0.62 * clamp(1 - Math.max(0, x - W) / 76) ** 1.5 * clamp(1 - Math.max(0, y - D) / 34) ** 1.5 * clamp((x - 10) / 30) * clamp((y - 6) / 24);
  }, box(reach));
  // The lid: its edge, its frame, its screen.
  const lid = new Plane(0), back = new Plane(-7);
  for (const side of [[lid.at(W, 0), back.at(W, 0), back.at(W, LID), lid.at(W, LID)], [lid.at(0, LID), lid.at(W, LID), back.at(W, LID), back.at(0, LID)]]) {
    print.paper(poly(side));
    print.blue.add(poly(side), 1, box(side));
    print.pink.add(poly(side), 1, box(side));
  }
  const frame = lid.rect(0, 0, W, LID);
  print.paper(round(frame, 8));
  print.blue.add(round(frame, 8), 1, box(frame));
  print.blue.erase(round(SCREEN, 4));
  print.blue.erase(poly(lid.disc(W / 2, LID - 5.5, 1.9)));
  // The base: two sides and the top, then the tray the files stand in.
  const top = [P(0, 0, H), P(W, 0, H), P(W, D, H), P(0, D, H)], foot = [P(0, 0, 0), P(W, 0, 0), P(W, D, 0), P(0, D, 0)];
  const right = [top[1]!, top[2]!, foot[2]!, foot[1]!], left = [top[3]!, top[2]!, foot[2]!, foot[3]!];
  print.paper(poly(right));
  print.blue.add(poly(right), 1, box(right));
  print.pink.add(poly(right), 1, box(right));
  print.paper(poly(left));
  print.blue.add(poly(left), 1, box(left));
  print.paper(poly(top));
  print.blue.add(poly(top), 0.24, box(top));
  const tray = [P(8, 25, H), P(W - 8, 25, H), P(W - 8, 138, H), P(8, 138, H)];
  print.blue.tint(poly(tray), 0.66, box(tray));
  const pad = [P(98, 146, H), P(164, 146, H), P(164, 161, H), P(98, 161, H)];
  print.blue.erase(round(pad, 3));
  print.blue.context.lineWidth = 1.5;
  print.blue.context.stroke(round(pad, 3));
}

/** The computer itself never changes: it is printed once and kept. The screen's glow is kept per level. */
function computer(print: Print, glow: number) {
  print.kept("computer", ["blue", "pink"], BODY_BOX, () => body(print));
  const level = Math.round(glow / GLOW_STEP), [gx, gy] = HOME_AT;
  print.kept(`glow ${level}`, ["pink"], SCREEN_BOX, () => {
    print.pink.add(round(SCREEN, 4), (x, y) => clamp(level * GLOW_STEP * (1.04 - Math.hypot(x - gx, (y - gy) * 1.12) / 138)), box(SCREEN));
    // The mark's ring, left unprinted: where 버틀러 belongs.
    const context = print.pink.context;
    context.globalCompositeOperation = "destination-out";
    context.lineWidth = RING_WIDTH;
    context.stroke(poly(new Plane(0).disc(HOME_X, HOME_U, RING)));
    context.globalCompositeOperation = "source-over";
  });
}

/** Where 버틀러 rests: in front of the screen, in its glow. */
const HOME_X = W / 2 + 30, HOME_U = 127, HOME_AT = new Plane(0).at(HOME_X, HOME_U);
/** The mark's proportions (ring to bow), at the size the bow has at home. */
const BOW_HOME = 50, RING = (BOW_HOME * 840) / 596 / 2 / UNIT, RING_WIDTH = (BOW_HOME * 104) / 596;
/** How the mark lies on the leaning screen (a 2×2 frame), against flying free. */
const ON_SCREEN = [COS / UNIT, SIN / UNIT, (-LEAN_SIN * COS) / UNIT, (LEAN_SIN * SIN) / UNIT + LEAN_COS] as const;
const LID_FRAME = new Plane(0).rect(0, 0, W, LID), SCREEN = new Plane(0).rect(11, 13, W - 11, LID - 11);
const GLOW_STEP = 0.05;
const grown = ([x0, y0, x1, y1]: Box, by: number): Box => [x0 - by, y0 - by, x1 + by, y1 + by];
const SCREEN_BOX = grown(box(SCREEN), 3);
const BODY_BOX = grown(box([...new Plane(-7).rect(0, 0, W, LID), P(0, D + 40, 0), P(W + 84, D + 40, 0), P(W + 84, 0, 0), P(0, D, 0)]), 4);

function cards(print: Print, time: number) {
  const turn = turnAt(time), local = turn < 0 ? -1 : time - TURNS[turn]!;
  // Everything in the tray answers a sheet leaving its slot and landing back in it.
  const since = Math.min(...TURNS.map((start) => (time >= start + DOWN[1]! ? time - start - DOWN[1]! : 9))), lift = turn < 0 ? 9 : local - UP[0]!;
  const jolt = (rank: number) => {
    const landed = since - rank * 0.03, pulled = lift - rank * 0.03;
    const ring = (after: number, size: number, damping: number, speed: number) => (after > 0 && after < JOLT ? size * Math.exp(-damping * after) * Math.sin(speed * after) * clamp((JOLT - after) / 0.15) : 0);
    return ring(landed, -2.6, 7, 30) + ring(pulled, 1.8, 6, 20);
  };
  // The ring spreads from the sheet that moved: the one coming up now, or else the one that landed last.
  const moved = turn >= 0 && lift > 0 ? turn : TURNS.reduce((last, start, index) => (time >= start + DOWN[1]! ? index : last), 0);
  const source = CARDS.findIndex((card) => card.turn === moved);
  CARDS.forEach((card, index) => {
    const mine = card.turn !== undefined && card.turn === turn;
    const rank = Math.abs(index - source);
    if (card.turn === undefined) {
      const plane = new Plane(card.depth, jolt(rank)), t = card.tab ?? 0, top = card.top;
      const points = [plane.at(card.x0, -8), plane.at(card.x0 + DIVIDER, -8), plane.at(card.x0 + DIVIDER, top), plane.at(t + 54, top), plane.at(t + 47, top + 11), plane.at(t + 7, top + 11), plane.at(t, top), plane.at(card.x0, top)];
      const path = round(points, [0, 0, 5, 3, 4, 4, 3, 5]);
      print.paper(path);
      print.blue.add(path, card.blue, box(points));
      print.pink.add(path, card.pink, box(points));
      return;
    }
    // A sheet stands deep in its slot: only what is above the deck shows.
    const raise = card.top - SHEET_H + (mine ? raised(local) * RISE : jolt(rank)), plane = new Plane(card.depth, raise);
    const points = plane.rect(card.x0, Math.max(0, -raise - 8), card.x0 + SHEET_W, SHEET_H), path = round(points, [0, 0, 4, 4]);
    if (mine && raise > card.top - SHEET_H + 4) {
      // Up out of the tray, it shades the lid behind it.
      const fall = card.depth * 0.36, shade = points.map(([x, y]): Point => [x + fall, y - fall * 0.1]), context = print.blue.context;
      context.save();
      context.clip(round(LID_FRAME, 8));
      print.blue.add(poly(shade), 0.36 * clamp(raised(local) * 1.6), box(shade));
      context.restore();
    }
    print.paper(path);
    if (mine) {
      // Registration shows on this sheet only, and only while 버틀러 is printing it: each ink lands a touch off its
      // mark and slides into register as its pass is finished. Everything else on the paper never moves.
      const blue = inOut(span(local, BLUE[0]!, BLUE[1]!)), pink = inOut(span(local, PINK[0]!, PINK[1]!));
      const off = [[print.blue.context, OFF_MARK[0], blue], [print.pink.context, OFF_MARK[1], pink]] as const;
      for (const [context, [dx, dy], front] of off) {
        context.save();
        context.translate(dx * (1 - settle(front)), dy * (1 - settle(front)));
      }
      WORKS[card.turn!]!({ print, plane, x0: card.x0, blue, pink });
      for (const [context] of off) context.restore();
    }
    print.blue.context.lineWidth = 1.8;
    print.blue.context.stroke(path);
  });
}

/** Where 버틀러 is at `time`, and how hard it is flapping (0 at rest, 1 in full flight). */
export function butler(time: number): { at: Point; flap: number; away: number } {
  const sheetOf = (turn: number) => CARDS.find((card) => card.turn === turn)!;
  const over = (turn: number, local: number, sweep: number, height: number): Point => {
    const card = sheetOf(turn);
    return sheetPlane(card, local).at(mix(card.x0 + 10, card.x0 + SHEET_W - 10, sweep), SHEET_H + height);
  };
  const turn = turnAt(time);
  if (turn < 0) {
    if (time < TURNS[0]!) return { at: HOME_AT, flap: 0, away: 0 };
    // The flight home: a long arc back to the screen.
    const go = inOut(span(time, HOME, LANDED)), from = over(2, TURN, 0.5, 9);
    return { at: [mix(from[0], HOME_AT[0], go), mix(from[1], HOME_AT[1], go) - Math.sin(go * Math.PI) * 30], flap: Math.sin(Math.min(1, span(time, HOME, LANDED) * 1.25) * Math.PI) ** 0.5, away: 1 - go };
  }
  const local = time - TURNS[turn]!;
  if (local < 0.72) {
    // In: from home, or from the sheet just finished.
    const go = glide(span(local, 0, 0.72)), from = turn === 0 ? HOME_AT : over(turn - 1, TURN, 0.5, 9), to = over(turn, 0.72, 0, 27);
    return { at: [mix(from[0], to[0], go), mix(from[1], to[1], go) - Math.sin(go * Math.PI) * (turn === 0 ? 10 : 24)], flap: Math.sin(Math.min(1, go * 1.3) * Math.PI * 0.5), away: turn === 0 ? Math.min(1, go) : 1 };
  }
  if (local < PINK[1]!) {
    const sweep = local < (BLUE[1]! + PINK[0]!) / 2 ? inOut(span(local, BLUE[0]!, BLUE[1]!)) : 1 - inOut(span(local, PINK[0]!, PINK[1]!));
    return { at: over(turn, local, sweep, 27), flap: 0.72, away: 1 };
  }
  // Onto the top edge, and down with it.
  const go = inOut(span(local, PINK[1]!, SIT));
  return { at: over(turn, local, mix(0, 0.5, go), mix(27, 9, go) - Math.sin(go * Math.PI) * 8), flap: 0.72 * (1 - go), away: 1 };
}

/** The screen's glow: dimmer while 버틀러 is out, blooming when it lands. It changes in steps, an impression at a time. */
function glowAt(time: number): number {
  const bloom = time >= LANDED ? 0.16 * Math.exp(-4 * (time - LANDED)) : 0;
  return 0.9 - 0.2 * butler(time).away + bloom;
}

const TRAY_BOX = grown(box(CARDS.flatMap((card) => new Plane(card.depth).rect(card.x0, -8, card.x0 + DIVIDER, card.top + 12))), 7);
/** Everything a sheet touches during its turn: its whole way up, and the shade it throws on the lid. */
const REACH = TURNS.map((_, turn): Box => {
  const card = CARDS.find((other) => other.turn === turn)!;
  const [x0, y0, x1, y1] = box([0, RISE * 1.14].flatMap((up) => new Plane(card.depth, card.top - SHEET_H + up).rect(card.x0, 0, card.x0 + SHEET_W, SHEET_H)));
  return [x0 - 5, y0 - 5 - card.depth * 0.04, x1 + 5 + card.depth * 0.36, y1 + 5];
});

export const scene: Scene = {
  duration: 12,
  rest: 0,
  draw(print, time) {
    const now = butler(time), next = butler(time + 0.03);
    const bloom = time >= LANDED ? 0.16 * Math.exp(-4 * (time - LANDED)) : 0;
    computer(print, glowAt(time));
    cards(print, time);
    const beat = Math.sin(time * 34), idle = (1 - now.away) * (0.5 - 0.5 * Math.cos((time / 3) * Math.PI * 2));
    const fold = 1 - now.flap * 0.68 * (0.5 - 0.5 * beat) - 0.08 * idle;
    const ready = time < TURNS[0]! ? span(time, TURNS[0]! - 0.22, TURNS[0]!) : 0;
    // On the screen the bow lies in its plane, as the mark printed there; a third of the way out it is flying free.
    const free = clamp(now.away * 3);
    bow(print, {
      x: now.at[0],
      y: now.at[1] - now.flap * 3.4 * Math.cos(time * 34) - 1.6 * idle * free + ready * 2,
      size: mix(BOW_HOME, 42, now.away) * (1 - 0.08 * ready + bloom * 0.8),
      fold: fold * (1 - 0.22 * ready),
      tilt: clamp((next.at[0] - now.at[0]) * 0.07, -0.3, 0.3) * free,
      halo: 4.6 * free,
      lie: [mix(ON_SCREEN[0], 1, free), mix(ON_SCREEN[1], 0, free), mix(ON_SCREEN[2], 0, free), mix(ON_SCREEN[3], 1, free)],
    });
  },
  dirty(from, to) {
    const parts: Box[] = [];
    for (const time of [from, to]) {
      const [x, y] = butler(time).at, turn = turnAt(time);
      parts.push([x - 42, y - 34, x + 42, y + 32]);
      if (turn >= 0) parts.push(REACH[turn]!);
      const local = turn < 0 ? -1 : time - TURNS[turn]!;
      if ((local >= UP[0]! - 0.2 && local < UP[0]! + JOLT + 0.3) || TURNS.some((start) => time >= start + DOWN[1]! && time < start + DOWN[1]! + JOLT + 0.3)) parts.push(TRAY_BOX);
    }
    if (Math.round(glowAt(from) / GLOW_STEP) !== Math.round(glowAt(to) / GLOW_STEP)) parts.push(SCREEN_BOX);
    return parts.reduce((all, part): Box => [Math.min(all[0], part[0]), Math.min(all[1], part[1]), Math.max(all[2], part[2]), Math.max(all[3], part[3])]);
  },
};
