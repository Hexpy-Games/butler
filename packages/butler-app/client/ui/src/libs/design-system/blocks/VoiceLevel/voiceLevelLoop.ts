/** Levels per second the meter expects; it scrolls one bar per level. */
export const VOICE_LEVELS_PER_SECOND = 20;

const BAR = 2;
const PITCH = 4;
const FADE = 32;
/** Levels a new bar takes to grow to its full height. */
const GROW = 3;
const REST_OPACITY = 0.4;

interface VoiceLevelInputs {
  /** Appended to while recording; read on every frame. */
  levels: readonly number[];
  live: boolean;
  reduced: boolean;
}

/** `head` is how many levels have scrolled in; its fraction is the glide between two bars. */
function draw(canvas: HTMLCanvasElement, levels: readonly number[], head: number, grow: boolean) {
  const context = canvas.getContext("2d");
  if (!context) return;
  const scale = window.devicePixelRatio;
  const width = canvas.width / scale;
  const height = canvas.height / scale;
  context.setTransform(scale, 0, 0, scale, 0, 0);
  context.clearRect(0, 0, width, height);
  context.fillStyle = getComputedStyle(canvas).color;
  for (let index = Math.ceil(head) - 1; ; index--) {
    const age = head - index;
    const x = width - age * PITCH;
    if (x <= -BAR) return;
    const level = levels[index] ?? 0;
    const grown = grow ? 1 - (1 - Math.min(1, age / GROW)) ** 3 : 1;
    const bar = Math.max(BAR, level * grown * height);
    context.globalAlpha = (REST_OPACITY + (1 - REST_OPACITY) * level) * Math.max(0, Math.min(1, x / FADE));
    context.beginPath();
    context.roundRect(x, (height - bar) / 2, BAR, bar, BAR / 2);
    context.fill();
  }
}

/** Draws the levels; the frame loop exists only while `live`. Layout is read on resize, never per frame. */
export function startVoiceLevel(canvas: HTMLCanvasElement, { levels, live, reduced }: VoiceLevelInputs) {
  let head = levels.length;
  let last: number | undefined;
  let frame = 0;
  let width = 0;
  let height = 0;
  let ratio = 0;
  const grow = live && !reduced;
  const fit = () => {
    ratio = window.devicePixelRatio;
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    draw(canvas, levels, head, grow);
  };
  const tick = (time: number) => {
    const previous = head;
    const glide = reduced ? levels.length : head + (time - (last ?? time)) / 1000 * VOICE_LEVELS_PER_SECOND;
    last = time;
    // Stay within two levels of the newest, so late or bunched levels never leave the meter behind.
    head = Math.min(levels.length, Math.max(levels.length - 2, glide));
    if (window.devicePixelRatio !== ratio) fit();
    else if (head !== previous) draw(canvas, levels, head, grow);
    frame = window.requestAnimationFrame(tick);
  };
  const observer = new ResizeObserver(([entry]) => {
    ({ width, height } = entry!.contentRect);
    fit();
  });
  observer.observe(canvas);
  if (live) frame = window.requestAnimationFrame(tick);
  return () => {
    observer.disconnect();
    window.cancelAnimationFrame(frame);
  };
}
