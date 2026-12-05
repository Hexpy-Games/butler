// "곧장" — why the vault is safe, as one small job. The key is kept apart from the
// vault, in the computer's own key drawer; it opens the vault. 버틀러 (the bow tie) hands in a slip that says what it
// wants done, and flies off. What comes out never goes to 버틀러: it passes under a cover, straight to the page, and
// shows there only as dots. Then the key goes home. Rest is time 0: signed in, the vault shut, the key put away.
// Nothing that stands still ever moves: the only registration drift is on a dot while it is being printed.
import { bezier, clamp, glide, inOut, mix, settle, span, spring, type Point } from "../illust-shared/draw";
import type { Print, Scene } from "../illust-shared/engine";
import { bow } from "../illust-shared/mark";
import { DUCT_CORNER, DUCT_LENGTH, KEYHOLE, PERCH, SECRET, SLOT_MID, drawer, key, keyHome, passing, rise, slip, still, typed, unlocked } from "./parts";
import { COS, P, SIN, frameBetween, type Frame } from "./world";

const easeIn = bezier(0.5, 0, 0.9, 0.4);
export const DURATION = 12;

// The loop, in seconds.
const CLEAR = 0.45;                 // the page lets go of the last sign-in
const OPEN = 0.9, LIFT = 1.35, FLY = 1.95, IN = 2.55, TURNED = 2.9;   // the drawer, the key, the lock
const ASK = 2.75, AT_SLOT = 4.0, DROPPED = 4.5;                        // 버틀러 and its slip
const SENT = 4.85, ARRIVED = 6.75;                                     // under the cover
const DOTS = 6.75, DOT_EVERY = 0.2, SIGNED = 7.65;
const HOME = 7.45, LANDED = 8.4;                                       // 버틀러 back on the window
const LOCK = 8.3, BACK = 8.65, DOWN = 9.45, PUT = 9.9, SHUT = 10.45;   // the key goes home

const add = (a: Point, b: Point): Point => [a[0] + b[0], a[1] + b[1]];
const between = (a: Point, b: Point, t: number): Point => [mix(a[0], b[0], t), mix(a[1], b[1], t)];

/** How far out the key drawer is. */
function drawerOut(time: number): number {
  if (time < BACK - 0.35) return settle(span(time, OPEN, OPEN + 0.5)) * (1 - inOut(span(time, FLY + 0.15, FLY + 0.65)));
  return settle(span(time, BACK - 0.35, BACK + 0.15)) * (1 - inOut(span(time, PUT, SHUT)));
}

/** The key lying in its drawer, and standing at the lock (its tip in the keyhole). */
const LYING: Frame = [COS, SIN, -COS, SIN], STANDING: Frame = [COS, -SIN, 0, 1];
const AT_LOCK = { x: KEYHOLE.x - 15, y: KEYHOLE.y, z: KEYHOLE.z };

/** Where the key is, how it lies, and how far it is turned in the lock; null while it is put away. */
function keyAt(time: number): { at: Point; frame: Frame; turn: number } | null {
  if (time < OPEN + 0.12 || time > SHUT - 0.1) return null;
  const home = keyHome(drawerOut(time)), above = { x: keyHome(1).x, y: home.y, z: 66 };
  const out = time < LOCK;
  // Out: up from the drawer, across to the lock, in. Back: the same way, the other way round.
  const up = out ? inOut(span(time, LIFT, FLY)) : 1 - inOut(span(time, DOWN, PUT));
  const go = out ? glide(span(time, FLY, IN)) : 1 - inOut(span(time, BACK, DOWN));
  const turn = out ? inOut(span(time, IN + 0.05, TURNED)) : 1 - inOut(span(time, LOCK, BACK - 0.05));
  const lifted = { x: mix(home.x, above.x, up), y: home.y, z: mix(home.z, above.z, up) };
  const x = mix(lifted.x, AT_LOCK.x, go), y = mix(lifted.y, AT_LOCK.y, go), z = mix(lifted.z, AT_LOCK.z, go) + Math.sin(clamp(go) * Math.PI) * 7;
  const stand = inOut(clamp(up * 0.5 + clamp(go) * 0.8));
  const frame = frameBetween(LYING, STANDING, stand);
  return { at: P(x, y, z), frame: [frame[0], frame[1], frame[2] * (1 - 0.55 * turn), frame[3] * (1 - 0.55 * turn)], turn };
}

const OVER_SLOT = add(SLOT_MID, [0, -40]), WATCH = add(DUCT_CORNER, [4, -52]);

/** Where 버틀러 is, and how hard it is flapping (0 at rest on the window, 1 in full flight). */
function butler(time: number): { at: Point; flap: number; away: number } {
  if (time < ASK) return { at: PERCH, flap: 0, away: 0 };
  if (time < AT_SLOT) {
    const go = glide(span(time, ASK, AT_SLOT));
    return { at: add(between(PERCH, OVER_SLOT, go), [0, -Math.sin(clamp(go) * Math.PI) * 20]), flap: 0.42 + 0.3 * Math.sin(clamp(go) * Math.PI), away: clamp(go * 4) };
  }
  if (time < DROPPED) return { at: add(OVER_SLOT, [0, Math.sin(span(time, AT_SLOT, DROPPED) * Math.PI) * 4]), flap: 0.5, away: 1 };
  if (time < HOME) {
    const go = glide(span(time, DROPPED, DROPPED + 0.95));
    return { at: add(between(OVER_SLOT, WATCH, go), [0, -Math.sin(clamp(go) * Math.PI) * 14]), flap: 0.42 + 0.26 * Math.sin(clamp(go) * Math.PI), away: 1 };
  }
  const go = inOut(span(time, HOME, LANDED));
  return { at: add(between(WATCH, PERCH, go), [0, -Math.sin(go * Math.PI) * 26]), flap: 0.7 * (1 - go), away: 1 - go };
}

export const scene: Scene = {
  duration: DURATION,
  rest: 0,
  draw(print: Print, time: number) {
    still(print);
    drawer(print, drawerOut(time));
    // The lock: open from the key's turn until it turns back; the hatch lifts just before something is sent.
    const open = time < LOCK ? settle(span(time, TURNED - 0.12, TURNED + 0.3)) : 1 - inOut(span(time, LOCK + 0.1, LOCK + 0.4));
    const hatch = time < ARRIVED ? settle(span(time, SENT - 0.4, SENT - 0.05)) : 1 - inOut(span(time, ARRIVED + 0.5, ARRIVED + 0.95));
    unlocked(print, time < TURNED - 0.12 || time > LOCK + 0.4 ? 0 : open, hatch);
    // Under the cover: only the swell of the cover's own dots says where it is.
    const sent = span(time, SENT, ARRIVED);
    passing(print, mix(-22, DUCT_LENGTH + 10, inOut(sent) * 0.5 + sent * 0.5), clamp(sent * 8) * clamp((1 - sent) * 7));
    rise(print, settle(span(time, ARRIVED - 0.28, ARRIVED + 0.3)), 1 - inOut(span(time, SIGNED, SIGNED + 0.5)));
    // On the page: the dots come up one ink after the other; before the loop comes round they are let go.
    const gone = easeIn(span(time, CLEAR, CLEAR + 0.4)), before = time < DOTS;
    const shown = SECRET.map((_, index) => (before ? 1 - gone : spring(span(time, DOTS + index * DOT_EVERY, DOTS + index * DOT_EVERY + 0.5), 7, 11)));
    const off = SECRET.map((_, index): Point => {
      const landing = before ? 1 : settle(span(time, DOTS + index * DOT_EVERY + 0.05, DOTS + index * DOT_EVERY + 0.6));
      return [2.8 * (1 - landing), -2 * (1 - landing)];
    });
    typed(print, shown, off, before ? 1 - gone : settle(span(time, SIGNED, SIGNED + 0.45)));
    const moving = keyAt(time);
    if (moving) key(print, moving.at, moving.frame, 1.2);
    const now = butler(time), next = butler(time + 0.03);
    // The slip: taken out as 버틀러 leaves, carried under it, let down into the slot.
    if (time > ASK - 0.05 && time < DROPPED + 0.02) {
      const drop = inOut(span(time, AT_SLOT + 0.08, DROPPED));
      slip(print, add(now.at, [0, 24 + drop * 34]), spring(span(time, ASK, ASK + 0.4), 8, 10), drop > 0 ? drop : 0);
    }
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
