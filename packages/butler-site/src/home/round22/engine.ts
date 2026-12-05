// Round 17: the one timeline engine behind all three simulations.
//
// A scenario is a list of cues (a time and a few DOM writes). Each write only flips an attribute or sets a
// transform; the motion itself is CSS transitions and Web Animations on transform and opacity, which the
// compositor runs. Nothing is laid out or painted per frame and there is no per-frame script: between cues the
// main thread is idle, so the frame rate does not depend on it.

export interface Ctx {
  root: HTMLElement;
  /** True while a state is applied at once (reset, reduced-motion still): no transitions, no animations. */
  instant: boolean;
  el(key: string): HTMLElement;
  /** Where each moved element currently is (its translate), so targets inside it can be found without reading a mid-flight box. */
  shift: Map<string, { x: number; y: number }>;
  anims: Animation[];
}
export type Step = (ctx: Ctx) => void;
export interface Cue { at: number; run: Step }
export interface Scenario { cues: Cue[]; total: number; still: number }

/** Builds a scenario with a running clock: `wait` advances it, `go` runs steps at the current time. */
export function script() {
  const cues: Cue[] = [];
  let now = 0, still = 0;
  const api = {
    get now() { return now; },
    wait(ms: number) { now += ms; return api; },
    go(...steps: Step[]) { for (const run of steps) cues.push({ at: now, run }); return api; },
    /** Steps at an offset from the current time, without moving the clock. */
    after(ms: number, ...steps: Step[]) { for (const run of steps) cues.push({ at: now + ms, run }); return api; },
    /**
     * Streams `text` into `key` the way an answer arrives in the app: no typewriter and no caret, a burst of a few
     * tokens about every 100 ms (the gateway's flush), each new piece fading in. `first` runs with the first burst
     * (the bubble exists only once there is text), `each` with every burst (the view stays pinned to the bottom).
     */
    flow(key: string, text: string, each: Step[] = [], first: Step[] = []) {
      bursts(text).forEach((_, index) => { api.go(show(`${key}.${index}`), ...(index === 0 ? first : []), ...each); now += BURST_MS; });
      return api;
    },
    /** The reduced-motion still is the state at this point. */
    stillHere() { still = now; return api; },
    end(): Scenario { return { cues: [...cues].sort((a, b) => a.at - b.at), total: now, still: still || now }; },
  };
  return api;
}

/** The gateway flushes a session's text about every 100 ms. */
export const BURST_MS = 100;
/** One answer as the bursts it arrives in: two or three words each. The same text always splits the same way. */
export function bursts(text: string): string[] {
  const tokens = text.match(/\S+\s*/gu) ?? [];
  let seed = 7;
  for (const char of text) seed = (seed * 31 + (char.codePointAt(0) ?? 0)) >>> 0;
  const parts: string[] = [];
  for (let at = 0; at < tokens.length;) {
    seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
    const take = 2 + ((seed >>> 16) % 2);
    parts.push(tokens.slice(at, at + take).join(""));
    at += take;
  }
  return parts;
}

const EASE = "cubic-bezier(0.22, 0.61, 0.2, 1)";
const GLIDE_X = "cubic-bezier(0.45, 0, 0.25, 1)";
const GLIDE_Y = "cubic-bezier(0.3, 0, 0.1, 1)";

/** The element's box in the simulation's own pixels (layout offsets, so scale and running transforms do not matter). */
export function boxOf(ctx: Ctx, key: string) {
  const element = ctx.el(key);
  let x = 0, y = 0;
  for (let node: HTMLElement | null = element; node && node !== ctx.root; node = node.offsetParent as HTMLElement | null) { x += node.offsetLeft; y += node.offsetTop; }
  for (let up = element.parentElement; up && up !== ctx.root; up = up.parentElement) {
    const moved = up.dataset.k ? ctx.shift.get(up.dataset.k) : undefined;
    if (moved) { x += moved.x; y += moved.y; }
  }
  return { x, y, width: element.offsetWidth, height: element.offsetHeight };
}

export const show = (...keys: string[]): Step => (ctx) => { for (const key of keys) ctx.el(key).dataset.live = ""; };
export const hide = (...keys: string[]): Step => (ctx) => { for (const key of keys) delete ctx.el(key).dataset.live; };
/** Sets a plain attribute on an element the app's block owns (who holds the tab), without re-rendering it. */
export const attr = (key: string, name: string, value: string): Step => (ctx) => { ctx.el(key).setAttribute(name, value); };
export const flag = (key: string, name: string, on = true): Step => (ctx) => { if (on) ctx.el(key).setAttribute(`data-${name}`, ""); else ctx.el(key).removeAttribute(`data-${name}`); };

function place(ctx: Ctx, element: HTMLElement, transform: string, ms: number, ease: string) {
  element.style.transition = ctx.instant || ms === 0 ? "none" : `transform ${ms}ms ${ease}`;
  element.style.transform = transform;
}

/** Moves an element to a translate, eased. */
export const to = (key: string, x: number, y: number, ms = 600, ease = EASE): Step => (ctx) => {
  ctx.shift.set(key, { x, y });
  // A conversation scrolled up fades at its top edge, as the app's scroll areas do when they clip.
  if (key === "col") ctx.root.querySelector("[data-k='view']")?.toggleAttribute("data-up", y < -1);
  place(ctx, ctx.el(key), `translate3d(${x}px, ${y}px, 0)`, ms, ease);
};

/** The pointer: x on the outer element and y on the inner one, on two curves, so it travels a soft arc and settles. */
export const glide = (key: string, point: (ctx: Ctx) => { x: number; y: number }, ms = 900): Step => (ctx) => {
  const { x, y } = point(ctx);
  const outer = ctx.el(key), inner = outer.firstElementChild as HTMLElement;
  place(ctx, outer, `translate3d(${x}px, 0, 0)`, ms, GLIDE_X);
  place(ctx, inner, `translate3d(0, ${y}px, 0)`, ms, GLIDE_Y);
};

/** A point inside an element's box (fractions of its size), for the pointer. */
export const on = (key: string, fx = 0.5, fy = 0.5) => (ctx: Ctx) => { const box = boxOf(ctx, key); return { x: box.x + box.width * fx, y: box.y + box.height * fy }; };
export const at = (x: number, y: number) => () => ({ x, y });

/** Scrolls a conversation so that `key` rests at the bottom of its view (plus `extra` room below it). */
export const scroll = (key: string, ms = 620, extra = 0, column = "col", view = "view"): Step => (ctx) => {
  const item = ctx.el(key), list = ctx.el(column);
  // Layout offsets up to the column (a rising item is its own offset parent while it is transformed; the sum is the same).
  let top = 0;
  for (let node: HTMLElement | null = item; node && node !== list; node = node.offsetParent as HTMLElement | null) top += node.offsetTop;
  const y = ctx.el(view).clientHeight - (top + item.offsetHeight) - extra;
  to(column, 0, y, ms)(ctx);
};
/** Follows a message as it comes in: scrolls only if `key` would otherwise end below the view (never back up). */
export const follow = (key: string, ms = 420, extra = 0, column = "col", view = "view"): Step => (ctx) => {
  const item = ctx.el(key), list = ctx.el(column);
  let top = 0;
  for (let node: HTMLElement | null = item; node && node !== list; node = node.offsetParent as HTMLElement | null) top += node.offsetTop;
  const y = ctx.el(view).clientHeight - (top + item.offsetHeight) - extra;
  if (y < (ctx.shift.get(column)?.y ?? 0) - 0.5) to(column, 0, y, ms)(ctx);
};
/**
 * A bubble that is still being written ends under its last line, as a streaming answer does in the app: the
 * bubble is laid out whole and clipped (rounded) below `key`; `key` omitted shows all of it. Layout never changes.
 */
export const grow = (key?: string, ms = 260): Step => (ctx) => {
  const line = key ? ctx.el(key) : null;
  const bubble = (line ?? ctx.root).closest<HTMLElement>("[data-test-class='assistant-bubble']") ?? (key ? null : ctx.root.querySelector<HTMLElement>("[data-grow]"));
  if (!bubble) return;
  bubble.dataset.grow = "";
  const style = getComputedStyle(bubble);
  let cut = 0;
  if (line) {
    const box = bubble.getBoundingClientRect(), at = line.getBoundingClientRect();
    const scale = box.height / bubble.offsetHeight || 1;
    cut = Math.max(0, bubble.offsetHeight - ((at.bottom - box.top) / scale + parseFloat(style.paddingBottom)));
  }
  bubble.style.transition = ctx.instant || ms === 0 ? "none" : `clip-path ${ms}ms cubic-bezier(0.22, 0.61, 0.2, 1)`;
  bubble.style.clipPath = `inset(0 0 ${cut.toFixed(1)}px 0 round ${style.borderBottomLeftRadius})`;
};
/** Scrolls so that the top of `key` rests `inset` below the top of the view. */
export const scrollTop = (key: string, ms = 620, inset = 0, column = "col"): Step => (ctx) => {
  const item = ctx.el(key), list = ctx.el(column);
  let top = 0;
  for (let node: HTMLElement | null = item; node && node !== list; node = node.offsetParent as HTMLElement | null) top += node.offsetTop;
  to(column, 0, inset - top, ms)(ctx);
};

/** Types the text in `key` (one span per character) with a caret that hops with each key. */
export const type = (key: string, perChar = 78): Step => (ctx) => {
  const line = ctx.el(key);
  line.style.setProperty("--n-key", `${perChar}ms`);
  line.dataset.live = "";
  const caret = line.querySelector<HTMLElement>("[data-caret]");
  const chars = [...line.querySelectorAll<HTMLElement>("[data-ch]")];
  if (!caret || chars.length === 0) return;
  const stops = [0, ...chars.map((char) => char.offsetLeft + char.offsetWidth)];
  const end = `translate3d(${stops[stops.length - 1]}px, 0, 0)`;
  if (ctx.instant) { caret.style.transform = end; return; }
  const frames = stops.map((x, index) => ({ transform: `translate3d(${x}px, 0, 0)`, offset: index / (stops.length - 1), easing: "cubic-bezier(0.1, 0.9, 0.2, 1)" }));
  ctx.anims.push(caret.animate(frames, { duration: perChar * chars.length, fill: "forwards" }));
};
/** Clears typed text (the message was sent). */
export const clear = (key: string): Step => (ctx) => {
  const line = ctx.el(key);
  line.style.setProperty("--n-key", "0ms");
  delete line.dataset.live;
  const caret = line.querySelector<HTMLElement>("[data-caret]");
  if (caret) { for (const anim of caret.getAnimations()) anim.cancel(); caret.style.transform = ""; }
};

/** A press: the element dips for a moment. */
export const press = (key: string, ms = 170): Step => (ctx) => {
  if (ctx.instant) return;
  ctx.anims.push(ctx.el(key).animate([{ transform: "scale(1)" }, { transform: "scale(0.94)", offset: 0.4 }, { transform: "scale(1)" }], { duration: ms, easing: "ease-out" }));
};

export const call = (run: (ctx: Ctx) => void): Step => run;

export interface Player {
  play(): void; pause(): void; still(): void; restart(): void; dispose(): void;
  /** The state at `ms`, applied at once (round 35: a pinned scene going back a step). */
  seek(ms: number): void;
  /** Plays on from where it is and holds at `ms` (round 35: a pinned scene playing up to the line on screen). A moment already passed is applied at once. */
  playTo(ms: number): void;
}

/** Plays a scenario on `root`; `bar` (optional) shows its progress. */
export function createPlayer(root: HTMLElement, scenario: Scenario, bar: HTMLElement | null, onEnded: () => void): Player {
  const ctx: Ctx = {
    root, instant: false, shift: new Map(), anims: [],
    el(key) { const found = root.querySelector<HTMLElement>(`[data-k="${key}"]`); if (!found) throw new Error(`simulation: no element "${key}"`); return found; },
  };
  let elapsed = 0, startedAt = 0, timer = 0, index = 0, playing = false, disposed = false, stopAt = Infinity;
  const progress = bar?.animate([{ transform: "scaleX(0)" }, { transform: "scaleX(1)" }], { duration: scenario.total, fill: "both" }) ?? null;
  progress?.pause();
  const instantly = (run: () => void) => {
    ctx.instant = true; root.dataset.instant = "";
    run();
    void root.offsetWidth; // one style flush with transitions off
    delete root.dataset.instant; ctx.instant = false;
  };
  const clearState = () => {
    for (const anim of ctx.anims) anim.cancel();
    ctx.anims.length = 0; ctx.shift.clear();
    for (const live of root.querySelectorAll<HTMLElement>("[data-live]")) delete live.dataset.live;
    for (const moved of root.querySelectorAll<HTMLElement>("[data-mv]")) { moved.style.transition = "none"; moved.style.transform = ""; }
    for (const flagged of root.querySelectorAll<HTMLElement>("[data-on]")) flagged.removeAttribute("data-on");
    for (const up of root.querySelectorAll<HTMLElement>("[data-up]")) up.removeAttribute("data-up");
  };
  const running = () => root.getAnimations({ subtree: true }).filter((anim) => anim !== progress);
  const due = () => { const now = elapsed + (playing ? performance.now() - startedAt : 0); while (index < scenario.cues.length && scenario.cues[index]!.at <= now) scenario.cues[index++]!.run(ctx); return now; };
  const tick = () => {
    if (disposed || !playing) return;
    const now = due();
    if (now >= scenario.total) { playing = false; onEnded(); return; }
    if (now >= stopAt) { api.pause(); return; }
    const next = Math.min(stopAt, index < scenario.cues.length ? Math.min(scenario.total, scenario.cues[index]!.at) : scenario.total);
    timer = window.setTimeout(tick, Math.max(1, next - now));
  };
  const api: Player = {
    play() {
      if (playing || disposed) return;
      playing = true; startedAt = performance.now();
      for (const anim of running()) if (anim.playState === "paused") anim.play();
      progress?.play();
      tick();
    },
    pause() {
      if (!playing) return;
      elapsed += performance.now() - startedAt; playing = false;
      window.clearTimeout(timer);
      for (const anim of running()) if (anim.playState === "running") anim.pause();
      progress?.pause();
    },
    restart() {
      api.pause(); elapsed = 0; index = 0;
      instantly(() => { clearState(); while (index < scenario.cues.length && scenario.cues[index]!.at <= 0) scenario.cues[index++]!.run(ctx); });
      if (progress) progress.currentTime = 0;
    },
    still() {
      api.pause(); elapsed = scenario.still; index = 0;
      instantly(() => { clearState(); while (index < scenario.cues.length && scenario.cues[index]!.at <= scenario.still) scenario.cues[index++]!.run(ctx); });
      if (progress) progress.currentTime = scenario.still;
    },
    seek(ms) {
      api.pause(); stopAt = Infinity; elapsed = Math.min(ms, scenario.total); index = 0;
      instantly(() => { clearState(); while (index < scenario.cues.length && scenario.cues[index]!.at <= elapsed) scenario.cues[index++]!.run(ctx); });
    },
    playTo(ms) {
      const now = elapsed + (playing ? performance.now() - startedAt : 0);
      if (now > ms) { api.seek(ms); return; }
      stopAt = Math.min(ms, scenario.total - 1);
      api.play();
    },
    dispose() { disposed = true; window.clearTimeout(timer); for (const anim of ctx.anims) anim.cancel(); progress?.cancel(); },
  };
  return api;
}

// The camera (round 44, owner 2026-12-06): a scene's window sits on a stage that clips it, and the camera frames a
// part of the window: the whole of it, its full width, the composer, a card, the document. A shot is a box in the
// window's own pixels; the stage shows it as large as it fits, centred. One transform on the window's holder, eased
// by CSS, so nothing is laid out while it moves. Without a stage (`data-cam` on the holder) every camera step is
// a no-op and the scene plays in a plain window as before.
export interface Shot { x: number; y: number; width: number; height: number }
export interface Lens { /** The stage's width over its height. */ aspect: number; /** The window's own size. */ width: number; height: number }
export type Framing = (ctx: Ctx, lens: Lens) => Shot;
const CAM_EASE = "cubic-bezier(0.5, 0, 0.14, 1)";
/** Following something that keeps moving: no ease-in, so a new target does not stall the move under way. */
export const CAM_FOLLOW = "cubic-bezier(0.2, 0.7, 0.2, 1)";
type Holder = HTMLElement & { shot?: Shot };

/** Puts the holder where its shot fills the stage. Also called when the stage changes size. */
export function point(holder: HTMLElement, ms = 0, ease = CAM_EASE) {
  const stage = holder.parentElement, shot = (holder as Holder).shot;
  if (!stage || !shot) return;
  const width = stage.clientWidth, height = stage.clientHeight;
  if (!width || !height) return;
  const scale = Math.min(width / shot.width, height / shot.height);
  const x = width / 2 - (shot.x + shot.width / 2) * scale, y = height / 2 - (shot.y + shot.height / 2) * scale;
  holder.style.transition = ms ? `transform ${ms}ms ${ease}` : "none";
  holder.style.transform = `translate3d(${x.toFixed(2)}px, ${y.toFixed(2)}px, 0) scale(${scale.toFixed(4)})`;
  holder.style.opacity = "1";
}
export const cam = (framing: Framing, ms = 1100, ease = CAM_EASE): Step => (ctx) => {
  const holder = ctx.root.parentElement as Holder | null, stage = holder?.parentElement;
  if (!holder || !stage || !holder.hasAttribute("data-cam")) return;
  const lens = { aspect: stage.clientWidth / Math.max(1, stage.clientHeight), width: ctx.root.offsetWidth, height: ctx.root.offsetHeight };
  holder.shot = roomy(framing(ctx, lens), lens);
  point(holder, ctx.instant ? 0 : ms, ease);
};
/**
 * A close shot that reaches an edge of the window steps back to show the desk past that edge (owner 2026-12-06: a
 * corner of the window is shown with the background of that corner, not cut flush). The shot keeps the stage's shape
 * by growing away from the edges it reaches. Shots of the window's full width already show the desk on both sides.
 */
function roomy(shot: Shot, lens: Lens): Shot {
  if (shot.width >= lens.width * 0.9) return shot;
  const room = shot.width * 0.06, near = 64; // near: a pane starts under the window's title row, and still counts as reaching the top
  let { x, y, width, height } = shot;
  const left = x <= near, right = x + width >= lens.width - near, top = y <= near, bottom = y + height >= lens.height - near;
  if (left && x > -room) { width += x + room; x = -room; }
  if (right) width = Math.max(width, lens.width + room - x);
  if (top && y > -room) { height += y + room; y = -room; }
  if (bottom) height = Math.max(height, lens.height + room - y);
  if (width / height < lens.aspect) { const extra = height * lens.aspect - width; x -= right && !left ? extra : left && !right ? 0 : extra / 2; width += extra; }
  else { const extra = width / lens.aspect - height; y -= bottom && !top ? extra : top && !bottom ? 0 : extra / 2; height += extra; }
  return { x, y, width, height };
}
const clamp = (value: number, low: number, high: number) => (high < low ? (low + high) / 2 : Math.min(high, Math.max(low, value)));
/** The whole window with the stage's background around it. */
export const whole = (margin = 30): Framing => (_, lens) => ({ x: -margin, y: -margin, width: lens.width + margin * 2, height: lens.height + margin * 2 });
/** The window's full width. `focus` is the y to keep in view (a message's bottom edge), resting `rest` down the shot. */
export const across = (focus?: (ctx: Ctx) => number, rest = 0.9, margin = 14): Framing => (ctx, lens) => {
  const width = lens.width + margin * 2, height = width / lens.aspect;
  const y = focus ? focus(ctx) - height * rest : (lens.height - height) / 2;
  return { x: -margin, y: clamp(y, -margin, lens.height + margin - height), width, height };
};
/** Close on one element, or on several taken together: at least `share` of the window's width, centred on them (kept inside the window). */
export const close = (keys: string | readonly string[], share = 0.62, margin = 14): Framing => (ctx, lens) => {
  const boxes = (typeof keys === "string" ? [keys] : keys).map((key) => boxOf(ctx, key));
  const left = Math.min(...boxes.map((box) => box.x)), top = Math.min(...boxes.map((box) => box.y));
  const box = { x: left, y: top, width: Math.max(...boxes.map((item) => item.x + item.width)) - left, height: Math.max(...boxes.map((item) => item.y + item.height)) - top };
  const full = lens.width + margin * 2;
  const width = Math.min(full, Math.max(box.width + 48, lens.width * share, (box.height + 40) * lens.aspect)), height = width / lens.aspect;
  return { x: clamp(box.x + box.width / 2 - width / 2, -margin, lens.width + margin - width), y: clamp(box.y + box.height / 2 - height / 2, -margin, lens.height + margin - height), width, height };
};
/** A pane at its full width. `at` runs from its top (0) to its bottom (1), for reading down it. */
export const pane = (key: string, at = 0, margin = 10): Framing => (ctx, lens) => {
  const box = boxOf(ctx, key), width = box.width + margin * 2, height = width / lens.aspect;
  return { x: box.x - margin, y: box.y - margin + Math.max(0, box.height + margin * 2 - height) * at, width, height };
};
/** One element whole, with a margin (the stage shows what is around it where the shapes differ). */
export const fit = (key: string, margin = 16): Framing => (ctx) => { const box = boxOf(ctx, key); return { x: box.x - margin, y: box.y - margin, width: box.width + margin * 2, height: box.height + margin * 2 }; };
/**
 * Pins a conversation to its end instead of its start, where it is now: while its width changes (a panel opening
 * beside it) its last lines stay where they are and the rest reflows above them, with no scrolling. `false` undoes it.
 */
export const anchor = (on: boolean, column = "col", view = "view"): Step => (ctx) => {
  const list = ctx.el(column);
  if (!on) { list.style.top = ""; list.style.bottom = ""; return; }
  const y = ctx.shift.get(column)?.y ?? 0, below = y + list.offsetHeight - ctx.el(view).clientHeight;
  list.style.transition = "none"; list.style.transform = "";
  list.style.top = "auto"; list.style.bottom = `${-below}px`;
  ctx.shift.set(column, { x: 0, y: 0 });
  ctx.el(view).toggleAttribute("data-up", y < -1);
};
/** The bottom edge of an element, for `across`. */
export const under = (key: string, extra = 0) => (ctx: Ctx) => { const box = boxOf(ctx, key); return box.y + box.height + extra; };
