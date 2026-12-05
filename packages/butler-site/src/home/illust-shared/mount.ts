// Shared by the section illustrations: runs one illustration in its element. Nothing global: every listener and observer
// belongs to the element and is removed by `stop`.
import { Print, type Box, type Inks, type Scene } from "./engine";

/** The sheet in design units; 600 × 400 when left out. */
export interface Sheet {
  width?: number;
  height?: number;
}

export interface Mounted {
  /** Draws the scene at `time` seconds and holds it (for captures, or while something covers the illustration). */
  hold(time: number): void;
  /** Lets go of a held frame: the loop goes on from there when on screen (and not under reduced motion). */
  release(): void;
  /** Milliseconds each of the last frames took to draw. */
  costs(): number[];
  /** How many impressions have been printed since it was mounted. */
  count(): number;
  stop(): void;
}

/** The running illustration of an element, for a page that wants to hold a frame or read its cost. */
export const mounted = new WeakMap<HTMLElement, Mounted>();

export function mount(root: HTMLElement, scene: Scene, sheet: Sheet = {}): Mounted {
  const WIDTH = sheet.width ?? 600, HEIGHT = sheet.height ?? 400;
  const canvases = [...root.querySelectorAll<HTMLCanvasElement>("canvas[data-plate]")];
  const plate = (name: string) => canvases.find((canvas) => canvas.dataset.plate === name)!;
  const print = new Print(plate("blue"), plate("pink"), plate("key"), WIDTH, HEIGHT);
  const reduced = matchMedia("(prefers-reduced-motion: reduce)"), dark = matchMedia("(prefers-color-scheme: dark)");
  let inks: Inks = { blue: "rgb(0,120,191)", pink: "rgb(255,72,176)", key: "#222326" };
  let visible = false, frame = 0, clock = scene.rest, last = 0, held: number | null = null;
  /** The loop time last printed, or null when the next impression must cover the whole sheet. */
  let printed: number | null = null;
  let offset = "";
  const costs: number[] = [];
  let count = 0;

  const readInks = () => {
    const style = getComputedStyle(root);
    const read: Inks = {
      blue: style.getPropertyValue("--illust-blue").trim() || inks.blue,
      pink: style.getPropertyValue("--illust-pink").trim() || inks.pink,
      key: style.color || inks.key,
    };
    // What is kept was printed in the two inks: it is only printed again when one of them changes.
    if (read.blue !== inks.blue || read.pink !== inks.pink) print.forget();
    if (read.blue !== inks.blue || read.pink !== inks.pink || read.key !== inks.key) printed = null;
    inks = read;
  };

  const draw = (time: number, still: boolean) => {
    const started = performance.now();
    const cssWidth = root.clientWidth || WIDTH, ratio = Math.min(window.devicePixelRatio || 1, cssWidth < 480 ? 3 : 2);
    if (print.resize(cssWidth, ratio)) printed = null;
    // The dots stay readable as dots: never finer than 4 CSS px.
    const pitch = Math.max(5.6, (4 * WIDTH) / cssWidth);
    if (pitch !== print.blue.pitch) print.forget();
    // Registration: the pink plate sits a touch off the blue, and stays there. Nothing that is not being printed
    // ever moves; a scene shows an impression landing by drawing that one layer off its mark and letting it settle.
    // Whole device pixels, so a plate is never resampled.
    const unit = cssWidth / WIDTH, land = (base: number) => Math.round(base * unit * ratio) / ratio;
    const next = `translate(${land(1.1)}px, ${land(0.9)}px)`;
    if (next !== offset) {
      offset = next;
      print.pink.canvas.style.transform = next;
    }
    const loop = ((time % scene.duration) + scene.duration) % scene.duration;
    let part: Box | null = null;
    if (printed !== null && !still && scene.dirty) {
      // Over the loop's seam, what changed is what changed up to the end plus what changed since the start.
      const spans = loop < printed ? [scene.dirty(printed, scene.duration - 1e-6), scene.dirty(0, loop)] : [scene.dirty(printed, loop)];
      part = spans.some((one) => one === null) ? null : (spans as Box[]).reduce((all, one): Box => [Math.min(all[0], one[0]), Math.min(all[1], one[1]), Math.max(all[2], one[2]), Math.max(all[3], one[3])]);
    }
    print.blue.mottle = 0.05;
    print.pink.mottle = 0.05;
    print.begin(inks, pitch, part);
    scene.draw(print, loop);
    print.end();
    printed = still ? null : loop;
    count += 1;
    costs.push(performance.now() - started);
    if (costs.length > 900) costs.shift();
  };

  const running = () => visible && !reduced.matches && held === null;
  const halt = () => {
    cancelAnimationFrame(frame);
    frame = 0;
  };
  const tick = (now: number) => {
    frame = requestAnimationFrame(tick);
    // Sixty frames of motion a second is plenty, also on a faster display.
    if (now - last < 15) return;
    clock += Math.min(0.1, (now - last) / 1000);
    last = now;
    draw(clock, false);
  };
  /** Starts or stops the loop to match the element's state; when stopped, leaves the right still. */
  const settle = () => {
    root.toggleAttribute("data-live", running());
    if (running()) {
      if (frame) return;
      last = performance.now();
      frame = requestAnimationFrame(tick);
      return;
    }
    halt();
    printed = null;
    draw(held ?? (reduced.matches ? scene.rest : clock), reduced.matches);
  };

  const seen = new IntersectionObserver(([entry]) => {
    const now = Boolean(entry?.isIntersecting);
    if (now === visible) return;
    visible = now;
    // Off screen nothing is drawn at all; the frame it stopped on stays.
    if (visible) settle();
    else {
      halt();
      root.removeAttribute("data-live");
    }
  });
  const sized = new ResizeObserver(() => {
    if (!frame) settle();
  });
  // The key plate takes the page's text colour, so a theme switch needs a fresh impression.
  const recolour = () => {
    readInks();
    if (!frame) settle();
  };
  const themed = new MutationObserver(recolour);

  readInks();
  settle();
  seen.observe(root);
  sized.observe(root);
  themed.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "class", "style"] });
  dark.addEventListener("change", recolour);
  reduced.addEventListener("change", settle);
  root.setAttribute("data-ready", "");

  const control: Mounted = {
    hold(time) {
      held = time;
      halt();
      readInks();
      draw(time, false);
    },
    release() {
      if (held === null) return;
      clock = held;
      held = null;
      printed = null;
      settle();
    },
    costs: () => [...costs],
    count: () => count,
    stop() {
      halt();
      seen.disconnect();
      sized.disconnect();
      themed.disconnect();
      dark.removeEventListener("change", recolour);
      reduced.removeEventListener("change", settle);
      mounted.delete(root);
    },
  };
  mounted.set(root, control);
  return control;
}
