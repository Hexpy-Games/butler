// The things in the vault picture — the slab (my computer), the vault on it, the key
// drawer in the slab's own side, the covered duct, the browser window — each printed in the two inks.
// Nothing here moves by itself: the scene says where everything is.
import { box, clamp, poly, round, type Point } from "../illust-shared/draw";
import type { Box, Print } from "../illust-shared/engine";
import { COS, D, H, P, SIN, W, WALL_X, WALL_Y, onFloor, placed, type Frame } from "./world";

const TAU = Math.PI * 2;
const grown = ([x0, y0, x1, y1]: Box, by: number): Box => [x0 - by, y0 - by, x1 + by, y1 + by];
const SHEET: Box = [0, 0, 600, 450];

function pill(x: number, y: number, w: number, h: number, r = h / 2): Path2D {
  const path = new Path2D();
  path.moveTo(x + r, y);
  path.arcTo(x + w, y, x + w, y + h, r);
  path.arcTo(x + w, y + h, x, y + h, r);
  path.arcTo(x, y + h, x, y, r);
  path.arcTo(x, y, x + w, y, r);
  path.closePath();
  return path;
}

function disc(x: number, y: number, r: number): Path2D {
  const path = new Path2D();
  path.arc(x, y, Math.max(0, r), 0, TAU);
  return path;
}

/** Knocks a line out of a plate: bare paper, as wide as `width`. */
function scratch(context: CanvasRenderingContext2D, path: Path2D, width: number): void {
  context.save();
  context.globalCompositeOperation = "destination-out";
  context.lineWidth = width;
  context.stroke(path);
  context.restore();
}

// ── The slab ────────────────────────────────────────────────────────────────────────────────────────────────────
const TOP = [P(0, 0, H), P(W, 0, H), P(W, D, H), P(0, D, H)];

function slab(print: Print): void {
  // Its shadow on the paper, in the warm ink: dense under the slab, breaking up as it falls away.
  const reach = [P(-54, 0, 0), P(W, 0, 0), P(W, D + 48, 0), P(-54, D + 48, 0)];
  print.pink.spray((px, py) => {
    const [x, y] = onFloor(px, py, 0);
    return 0.62 * clamp(1 - Math.max(0, -x) / 46) ** 1.5 * clamp(1 - Math.max(0, y - D) / 42) ** 1.5 * clamp((W - 8 - x) / 30) * clamp((y - 8) / 26);
  }, box(reach));
  const foot = [P(0, 0, 0), P(W, 0, 0), P(W, D, 0), P(0, D, 0)];
  const left = [TOP[0]!, TOP[3]!, foot[3]!, foot[0]!], right = [TOP[3]!, TOP[2]!, foot[2]!, foot[3]!];
  print.paper(poly(left));
  print.blue.add(poly(left), 1, box(left));
  print.paper(poly(right));
  print.blue.add(poly(right), 1, box(right));
  print.pink.add(poly(right), 1, box(right));
  print.paper(poly(TOP));
  // Its top: a light tone that thins out towards the viewer, so what stands on it reads clearly.
  print.blue.add(poly(TOP), (px, py) => 0.2 * clamp(1 - onFloor(px, py)[1] / (D * 0.62)) ** 1.4, box(TOP));
  const field = [P(10, 10, H), P(W - 10, 10, H), P(W - 10, D - 10, H), P(10, D - 10, H)], context = print.blue.context;
  scratch(context, round(field, 5), 2.2);
  context.lineWidth = 1.6;
  context.stroke(poly(TOP));
}

// ── The vault ───────────────────────────────────────────────────────────────────────────────────────────────────
const VX0 = 58, VX1 = 138, VY0 = 18, VY1 = 98, VZ = H + 78;
/** The middle of the vault's door (its left face), and of its right face. */
const DOOR = P(VX0, (VY0 + VY1) / 2, (H + VZ) / 2), SIDE = P((VX0 + VX1) / 2, VY1, (H + VZ) / 2);
/** The slot in the vault's top that a request goes into: its two ends and its middle. */
export const SLOT = [P(98, 40, VZ), P(98, 78, VZ)] as const;
export const SLOT_MID = P(98, 59, VZ);
/** Where the key's tip goes. */
export const KEYHOLE = { x: VX0, y: (VY0 + VY1) / 2, z: (H + VZ) / 2 + 1 };

const KEYHOLE_SHAPE = (() => {
  const path = disc(0, -2.5, 4.7);
  path.moveTo(-2.3, 0);
  path.lineTo(2.3, 0);
  path.lineTo(3.4, 9.5);
  path.lineTo(-3.4, 9.5);
  path.closePath();
  return path;
})();
const HATCH = pill(-13, 13, 26, 36, 10);

function vault(print: Print): void {
  const { blue, pink } = print;
  const top = [P(VX0, VY0, VZ), P(VX1, VY0, VZ), P(VX1, VY1, VZ), P(VX0, VY1, VZ)];
  const left = [top[0]!, top[3]!, P(VX0, VY1, H), P(VX0, VY0, H)], right = [top[3]!, top[2]!, P(VX1, VY1, H), P(VX0, VY1, H)];
  // Its shadow on the slab.
  const shadow = [P(VX0 - 15, VY0 + 13, H), P(VX1 - 15, VY0 + 13, H), P(VX1 - 15, VY1 + 13, H), P(VX0 - 15, VY1 + 13, H)];
  pink.add(round(shadow, 4), 1, box(shadow));
  print.paper(poly(left));
  blue.add(poly(left), 1, box(left));
  print.paper(poly(right));
  blue.add(poly(right), 1, box(right));
  pink.add(poly(right), 1, box(right));
  print.paper(poly(top));
  // The door: a round plate, its keyhole, four rivets.
  scratch(blue.context, placed(disc(0, 0, 27), WALL_X, DOOR), 2.3);
  blue.erase(placed(KEYHOLE_SHAPE, WALL_X, DOOR));
  for (const [u, v] of [[-33, -32], [33, -32], [33, 32], [-33, 32]] as const) blue.erase(placed(disc(u, v, 1.9), WALL_X, DOOR));
  // What it keeps, on its side: a card and a password.
  const card = pill(-31, -29, 27, 18, 3.2), stripe = new Path2D();
  stripe.rect(-31, -24.2, 27, 3.6);
  for (const plate of [blue, pink]) {
    scratch(plate.context, placed(card, WALL_Y, SIDE), 2.1);
    plate.erase(placed(stripe, WALL_Y, SIDE));
    for (const u of [6, 16.5, 27]) plate.erase(placed(disc(u, -20, 3.3), WALL_Y, SIDE));
    // The hatch the duct leaves by.
    plate.erase(placed(HATCH, WALL_Y, SIDE));
  }
  blue.context.lineWidth = 1.6;
  blue.context.stroke(placed(HATCH, WALL_Y, SIDE));
  blue.context.stroke(poly(top));
  // The slot in its top.
  blue.context.lineWidth = 3;
  blue.context.beginPath();
  blue.context.moveTo(SLOT[0][0], SLOT[0][1]);
  blue.context.lineTo(SLOT[1][0], SLOT[1][1]);
  blue.context.stroke();
}

/** The vault unlocked: the second ink comes up on its door (0..1), and the hatch's shutter lifts (0..1). */
export function unlocked(print: Print, door: number, hatch: number): void {
  const { blue, pink } = print;
  if (door > 0.01) {
    const band = disc(0, 0, 24.7);
    band.moveTo(24.7 - 9 * door, 0);
    band.arc(0, 0, 24.7 - 9 * door, 0, TAU);
    pink.context.fill(placed(band, WALL_X, DOOR), "evenodd");
  }
  // The shutter: down, the hatch is shut in solid blue; up, the light inside shows.
  const shut = new Path2D();
  shut.rect(-14, 13, 28, 26 * (1 - hatch));
  for (const plate of [blue, pink]) {
    plate.context.save();
    plate.context.clip(placed(HATCH, WALL_Y, SIDE));
    if (plate === blue) blue.context.fill(placed(shut, WALL_Y, SIDE));
    else if (hatch > 0.01) pink.add(placed(HATCH, WALL_Y, SIDE), 0.8 * hatch, grown(box([SIDE]), 44));
    plate.context.restore();
  }
}

// ── The key and its drawer ──────────────────────────────────────────────────────────────────────────────────────
const KEY = (() => {
  const path = new Path2D(), reach = Math.asin(1.9 / 7.6);
  path.arc(-11, 0, 7.6, reach, TAU - reach);
  for (const [x, y] of [[17.5, -1.9], [17.5, 5.2], [14.6, 5.2], [14.6, 1.9], [12.2, 1.9], [12.2, 6.4], [9.2, 6.4], [9.2, 1.9]] as const) path.lineTo(x, y);
  path.closePath();
  path.moveTo(-7.6, 0);
  path.arc(-11, 0, 3.4, 0, TAU);
  return path;
})();

/** The key, lying in `frame` at `at`: the warm ink, with a blue line round it and a sliver of paper kept clear. */
export function key(print: Print, at: Point, frame: Frame, size = 1, halo = 2.4): void {
  const path = placed(KEY, frame, at, size), { blue, pink } = print;
  for (const plate of [blue, pink]) {
    if (halo > 0.05) scratch(plate.context, path, halo * 2 + 1.4);
    plate.context.save();
    plate.context.globalCompositeOperation = "destination-out";
    plate.context.fill(path, "evenodd");
    plate.context.restore();
  }
  pink.context.fill(path, "evenodd");
  blue.context.lineWidth = 1.5;
  blue.context.stroke(path);
}

const DY0 = 30, DY1 = 96, DZ0 = 5, DZ1 = 25, DRAW = 34;
/** Where the key lies in its drawer when the drawer is out by `out` (0..1). */
export const keyHome = (out: number) => ({ x: -DRAW * out + 15, y: (DY0 + DY1) / 2, z: DZ1 - 3 });

/** The key drawer in the slab's own side: shut, its front shows what it keeps. */
export function drawer(print: Print, out: number): void {
  const { blue, pink } = print, e = DRAW * out;
  const front = [P(-e, DY0, DZ1), P(-e, DY1, DZ1), P(-e, DY1, DZ0), P(-e, DY0, DZ0)];
  if (e > 0.3) {
    const top = [P(-e, DY0, DZ1), P(0, DY0, DZ1), P(0, DY1, DZ1), P(-e, DY1, DZ1)], side = [P(-e, DY1, DZ1), P(0, DY1, DZ1), P(0, DY1, DZ0), P(-e, DY1, DZ0)];
    print.paper(poly(side));
    blue.add(poly(side), 1, box(side));
    pink.add(poly(side), 1, box(side));
    print.paper(poly(top));
    pink.add(poly(top), 0.22, box(top));
    blue.context.lineWidth = 1.5;
    blue.context.stroke(poly(top));
  }
  print.paper(poly(front));
  blue.add(poly(front), 1, box(front));
  const mid = P(-e, (DY0 + DY1) / 2, (DZ0 + DZ1) / 2);
  scratch(blue.context, poly(front), 1.7);
  blue.context.save();
  blue.context.globalCompositeOperation = "destination-out";
  blue.context.fill(placed(KEY, WALL_X, [mid[0] - 1, mid[1] - 1.2], 0.62), "evenodd");
  blue.context.restore();
}

// ── The duct ────────────────────────────────────────────────────────────────────────────────────────────────────
const TX0 = 88, TX1 = 108, TYA = 218, TYB = 238, TZ = H + 7;
// ── The browser window ──────────────────────────────────────────────────────────────────────────────────────────
const BX = 215, BY0 = 92, BW = 155, BH = 132, BZ = H + BH;
const DUCT = [[TX0, VY1], [TX1, VY1], [TX1, TYA], [BX, TYA], [BX, TYB], [TX0, TYB]] as const;
const DUCT_TOP = DUCT.map(([x, y]) => P(x, y, TZ));
const DUCT_PATH = round(DUCT_TOP, [0, 0, 3, 0, 0, 9]);
export const DUCT_BOX = grown(box(DUCT_TOP), 6);
/** How long the duct is, and where its corner is (the point 버틀러 watches from above). */
const CX = (TX0 + TX1) / 2, CY = (TYA + TYB) / 2;
export const DUCT_LENGTH = CY - VY1 + (BX - CX);
export const DUCT_CORNER = P(CX, CY, TZ);
/** How far along the duct the point of the paper (`px`, `py`) is. */
function along(px: number, py: number): number {
  const [x, y] = onFloor(px, py, TZ);
  return x + y < CX + CY ? y - VY1 : CY - VY1 + (x - CX);
}

function duct(print: Print): void {
  const { blue, pink } = print;
  const left = [P(TX0, VY1, TZ), P(TX0, TYB, TZ), P(TX0, TYB, H), P(TX0, VY1, H)], front = [P(TX0, TYB, TZ), P(BX, TYB, TZ), P(BX, TYB, H), P(TX0, TYB, H)];
  print.paper(poly(left));
  blue.add(poly(left), 1, box(left));
  print.paper(poly(front));
  blue.add(poly(front), 1, box(front));
  pink.add(poly(front), 1, box(front));
  print.paper(DUCT_PATH);
  blue.add(DUCT_PATH, 0.24, DUCT_BOX);
  blue.context.lineWidth = 1.5;
  blue.context.stroke(DUCT_PATH);
}

/** What goes through the duct is never seen: only the cover's own dots swell where it is passing (`at` along the duct). */
export function passing(print: Print, at: number, strength: number): void {
  if (strength <= 0.01) return;
  const tone = (px: number, py: number) => strength * Math.min(1, 1.25 * Math.exp(-(((along(px, py) - at) / 19) ** 2)));
  print.pink.add(DUCT_PATH, tone, DUCT_BOX);
  print.blue.add(DUCT_PATH, (px, py) => 0.8 * tone(px, py), DUCT_BOX);
  print.blue.context.lineWidth = 1.5;
  print.blue.context.stroke(DUCT_PATH);
}

const WIN = P(BX, BY0, BZ);
const on = (path: Path2D) => placed(path, WALL_X, WIN);
export const win = (u: number, v: number): Point => [WIN[0] + u * COS, WIN[1] + u * SIN + v];
const WINDOW = pill(0, 0, BW, BH, 9);
const FIELD = pill(26, 73, 103, 18), BUTTON = pill(26, 98, 103, 17), FACE = disc(77.5, 36, 9.5);
/** The password's dots, in the window's own units. */
export const SECRET = [42, 56.5, 71, 85.5].map((u) => [u, 82] as const);
const RISE_U = (TYA + TYB) / 2 - BY0;

function browser(print: Print): void {
  const { blue, pink } = print;
  // Its shadow: a strip on the slab where it stands.
  const strip = [P(BX - 8, BY0 + 6, H), P(BX, BY0 + 6, H), P(BX, BY0 + BW + 5, H), P(BX - 8, BY0 + BW + 5, H)];
  pink.add(round(strip, 3), 1, box(strip));
  print.paper(on(WINDOW));
  const context = blue.context;
  for (const u of [10, 18.5, 27]) context.fill(on(disc(u, 8.6, 2.4)));
  context.fill(on(pill(42, 6.3, 70, 4.6)));
  context.lineWidth = 1.4;
  context.beginPath();
  context.moveTo(...win(0, 17.5));
  context.lineTo(...win(BW, 17.5));
  context.stroke();
  // Who is signing in, their name, the password's field, the button.
  context.fill(on(FACE));
  context.lineWidth = 1.5;
  context.stroke(on(pill(26, 52, 103, 15)));
  context.fill(on(pill(33, 57.1, 48, 4.8)));
  context.stroke(on(FIELD));
  context.fill(on(BUTTON));
  context.lineWidth = 1.9;
  context.stroke(on(WINDOW));
}


/** What the page shows of the secret: dots, printed one ink after the other (`shown[n]` 0..1, `off` how far the second ink still is from its mark). */
export function typed(print: Print, shown: readonly number[], off: readonly Point[], done: number): void {
  const { blue, pink } = print;
  SECRET.forEach(([u, v], index) => {
    const size = shown[index] ?? 0, [dx, dy] = off[index] ?? [0, 0];
    if (size <= 0.02) return;
    blue.context.fill(on(disc(u, v, 4.3 * size)));
    pink.context.fill(placed(disc(u, v, 4.3 * Math.min(1, size)), WALL_X, [WIN[0] + dx, WIN[1] + dy]));
  });
  if (done > 0.01) {
    // Signed in: the button takes the second ink and a tick, the face fills in.
    pink.add(on(BUTTON), done, SHEET);
    pink.add(on(FACE), done, SHEET);
    const tick = new Path2D(), [a, b, c] = [[72, 106.5], [76, 110.3], [83.6, 102.4]] as const, t = clamp(done * 1.6);
    tick.moveTo(a[0], a[1]);
    tick.lineTo(a[0] + (b[0] - a[0]) * clamp(t * 2.4), a[1] + (b[1] - a[1]) * clamp(t * 2.4));
    if (t > 0.42) tick.lineTo(b[0] + (c[0] - b[0]) * clamp((t - 0.42) / 0.58), b[1] + (c[1] - b[1]) * clamp((t - 0.42) / 0.58));
    for (const plate of [blue, pink]) scratch(plate.context, on(tick), 2.6);
  }
}

/** The last stretch: from the duct's end up the window to the password's field, a dotted line drawn as far as `drawn`. */
export function rise(print: Print, drawn: number, fade: number): void {
  if (drawn <= 0.01 || fade <= 0.01) return;
  const points = [win(RISE_U, BH - 2), win(RISE_U, 82), win(131, 82)] as const, first = BH - 2 - 82, total = first + (RISE_U - 131), reach = total * drawn;
  const context = print.pink.context;
  context.save();
  context.lineWidth = 2.6;
  context.setLineDash([0.1, 5.4]);
  context.globalAlpha = fade;
  context.beginPath();
  context.moveTo(points[0][0], points[0][1]);
  const up = Math.min(reach, first) / first;
  context.lineTo(points[0][0] + (points[1][0] - points[0][0]) * up, points[0][1] + (points[1][1] - points[0][1]) * up);
  if (reach > first) {
    const across = (reach - first) / (total - first);
    context.lineTo(points[1][0] + (points[2][0] - points[1][0]) * across, points[1][1] + (points[2][1] - points[1][1]) * across);
  }
  context.stroke();
  context.restore();
}

/** The top edge of the window, where 버틀러 sits. */
export const PERCH = win(32, -10);

// ── A request ───────────────────────────────────────────────────────────────────────────────────────────────────
const SLIP = pill(-14, -9, 28, 18, 2.6);

/** The slip 버틀러 hands in: what it wants done, and nothing else. `sunk` 0..1 is how far it has gone into the slot. */
export function slip(print: Print, at: Point, size: number, sunk = 0): void {
  if (size <= 0.03 || sunk >= 0.99) return;
  const { blue, pink } = print, path = placed(SLIP, WALL_X, at, size);
  const contexts = [blue.context, pink.context, print.key];
  if (sunk > 0) {
    // Only what is still above the slot shows.
    const above = poly([[SLOT[0][0] - 60, SLOT[0][1] - 60 * (SIN / COS)], [SLOT[1][0] + 60, SLOT[1][1] + 60 * (SIN / COS)], [SLOT[1][0] + 60, 0], [SLOT[0][0] - 60, 0]]);
    for (const context of contexts) {
      context.save();
      context.clip(above);
    }
  }
  print.paper(path);
  blue.context.lineWidth = 1.6;
  blue.context.stroke(path);
  pink.context.fill(placed(disc(-6.5, 0, 3.6), WALL_X, at, size));
  blue.context.fill(placed(pill(0.5, -4.2, 9, 2.6), WALL_X, at, size));
  blue.context.fill(placed(pill(0.5, 1.4, 6, 2.6), WALL_X, at, size));
  if (sunk > 0) for (const context of contexts) context.restore();
}

/** Everything that never changes, printed once and kept: the slab, the window, the vault, the duct. */
export function still(print: Print): void {
  print.kept("still", ["blue", "pink"], SHEET, () => {
    slab(print);
    browser(print);
    vault(print);
    duct(print);
  });
}
