import { strict as assert } from "node:assert";
import type { Page } from "playwright";
import { settleFirstRun } from "./first-run-visual";

type IntroProbe = Window & {
  introGLDraws: number;
  /** Centre and size the ink mark was last drawn at, in canvas px. */
  introInk?: number[];
  /** The stage's opacity in every frame that waited for the reveal. */
  introWaiting: string[];
  /** The page's own frame callback: a fake clock must not pace frame sampling. */
  nativeFrame: typeof requestAnimationFrame;
};

/** Count actual GL submissions in the renderer, including the reveal's two passes, and follow the ink mark. */
export async function installIntroProbe(page: Page) {
  await page.addInitScript(() => {
    const state = window as unknown as IntroProbe;
    state.introGLDraws = 0;
    state.introWaiting = [];
    state.nativeFrame = window.requestAnimationFrame.bind(window);
    const gl = WebGL2RenderingContext.prototype;
    const draw = gl.drawArrays;
    gl.drawArrays = function (...args) {
      state.introGLDraws += 1;
      return draw.apply(this, args);
    };
    const marks = new WeakSet<WebGLUniformLocation>();
    const locate = gl.getUniformLocation;
    gl.getUniformLocation = function (program, name) {
      const location = locate.call(this, program, name);
      if (location && name === "uMark") marks.add(location);
      return location;
    };
    const three = gl.uniform3f, vector = gl.uniform3fv;
    gl.uniform3f = function (location, x, y, z) {
      if (location && marks.has(location)) state.introInk = [x, y, z];
      return three.call(this, location, x, y, z);
    };
    gl.uniform3fv = function (...args: [WebGLUniformLocation | null, Float32List]) {
      if (args[0] && marks.has(args[0])) state.introInk = Array.from(args[1]);
      return vector.apply(this, args);
    };
    const sample = () => {
      const waiting = document.querySelector('[data-first-run-screen] [data-intro="pending"]');
      if (waiting) state.introWaiting.push(getComputedStyle(waiting).opacity);
      state.nativeFrame(sample);
    };
    state.nativeFrame(sample);
  });
}

/** Nothing shows before the reveal, and the ink mark lands where the screen's mark is, at its size. */
export async function assertOpening(page: Page) {
  await settleFirstRun(page);
  const seen = await page.evaluate(() => {
    const state = window as unknown as IntroProbe;
    const mark = document.querySelector("[data-first-run-screen] [data-setup-mark]")!.getBoundingClientRect();
    const canvas = document.querySelector('[data-first-run-screen] [data-test-class~="wallpaper"]')!.getBoundingClientRect();
    const ink = state.introInk;
    return { waiting: state.introWaiting, ink: ink ? [canvas.left + ink[0]!, canvas.top + ink[1]!, ink[2]!] : null,
      mark: [mark.x + mark.width / 2, mark.y + mark.height / 2, mark.width] };
  });
  assert(seen.waiting.length > 0 && seen.waiting.every((opacity) => opacity === "0"), `text and mark hidden before the reveal: ${seen.waiting}`);
  assert(seen.ink && seen.ink.every((value, index) => Math.abs(value - seen.mark[index]!) < 1),
    `the ink mark lands on the screen's mark: ${JSON.stringify(seen)}`);
  return { waitingFrames: seen.waiting.length, ink: seen.ink, mark: seen.mark };
}

/** The settled intro must hold its last frame with no GL work for 1.5 seconds. */
export async function assertIntroIdle(page: Page) {
  await settleFirstRun(page);
  const before = await page.evaluate(() => (window as unknown as IntroProbe).introGLDraws);
  await page.waitForTimeout(1500);
  const after = await page.evaluate(() => (window as unknown as IntroProbe).introGLDraws);
  assert.equal(after - before, 0, "settled intro: 0 GL submissions over 1.5s");
  return { intervalMs: 1500, glSubmissions: after - before, revealSubmissions: before };
}
