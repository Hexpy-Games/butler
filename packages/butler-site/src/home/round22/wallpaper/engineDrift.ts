// The engine's side of drift modules: the drift controller, its frames drawn through the renderer with the print
// uniforms (keep-outs in the canvas's space), host and visibility from the schedule state, and the keyframe watchdog.
import { wallpaperContentRectUniform } from "./contentRect";
import type { WallpaperEventKind } from "./drift";
import { createDriftController, type DriftColumn, type DriftFrame } from "./driftController";
import type { DriftDebugState } from "./driftDebug";
import { createDriftKeepOut } from "./driftKeepOut";
import type { DriftLayers } from "./driftLayers";
import { createDriftLooks } from "./driftLooks";
import { WALLPAPER_DRIFT_SLOW_KEYFRAMES, wallpaperDriftHidden, wallpaperDriftHost } from "./driftScheduler";
import { createEngineWatchdog } from "./engineWatchdog";
import { measureWallpaperFrame, type WallpaperCanvasBox } from "./measure";
import type { WallpaperRenderer } from "./renderer";
import type { WallpaperScheduleState } from "./scheduler";
import { wallpaperDayPhase } from "./time";
import type { WallpaperClear } from "./engineTypes";
import type { WallpaperContentRect } from "./types";

export interface EngineDriftOptions {
  /** The display layers; without them drift modules hold still frames on the canvas. */
  layers: DriftLayers | null;
  /** Something else (the first-run intro) holds the canvas: the drift waits. */
  held(): boolean;
  renderer: WallpaperRenderer;
  box(): WallpaperCanvasBox;
  contentRect(): WallpaperContentRect | null;
  seed: number;
  /** A frame reached the base layer (reveals the first scene after `none`). */
  onDrawn(): void;
  onDegrade(first: boolean): void;
  onRetry(): void;
}

export interface EngineDrift {
  /** The drawn module drifts and the controller owns its frames. */
  owns(): boolean;
  /** A scene was handed to the renderer: start (under `state`'s host), refresh or stop the drift. */
  shown(hasScene: boolean, state: WallpaperScheduleState): void;
  /** The intro let go of the canvas: the base layer holds its last frame, which the first segment dissolves from. */
  handoff(state: WallpaperScheduleState, seeded: boolean): void;
  sync(state: WallpaperScheduleState): void;
  refresh(): void;
  repaint(): void;
  setColumn(rect: WallpaperContentRect | null): void;
  setContentRect2(rect: WallpaperContentRect | null): void;
  /** Site copy: the content keep-out moved with the page's scroll: live frames follow it (a still print redraws). */
  follow(): void;
  /** Site copy: the cleared centre; a change wakes live frames (a still print redraws). */
  setClear(clear: WallpaperClear): void;
  event(kind: WallpaperEventKind): void;
  /**
   * A setup card moved from `from` to `to` (client px; the content rect is already `to`): the keep-out eases there on
   * live frames now. `beat`: a step change, which also wakes the print (the focus look), as the intro print beat does.
   */
  setupCard(from: WallpaperContentRect | null, to: WallpaperContentRect, beat: boolean): void;
  debug(): DriftDebugState | null;
  dispose(): void;
}

export function createEngineDrift(options: EngineDriftOptions): EngineDrift {
  const { layers: drawLayers, renderer, box } = options;
  let column: WallpaperContentRect | null = null;
  let contentRect2: WallpaperContentRect | null = null;
  let scene = false;
  const looks = createDriftLooks();
  const keepOut = createDriftKeepOut(options.contentRect);
  // Site copy: the cleared centre. `move` is how fast it is changing (0..1): it rises with each change and dies away
  // in about half a second, and while it lasts the plates run a little out of register.
  type Four = readonly [number, number, number, number];
  const clear: { amount: number; move: number; at: number; from: Four } = { amount: 0, move: 0, at: 0, from: [0, 0, 0, 0] };
  const four = (a: Four, b: Four) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]) + Math.abs(a[3] - b[3]) < 0.5;
  const CLEAR_REST_MS = 140;
  const clearMove = (now: number) => { const move = clear.move * Math.exp(-(now - clear.at) / CLEAR_REST_MS); return move < 0.02 ? 0 : move; };
  const clearMoving = () => clearMove(performance.now()) > 0;
  // A moving setup keep-out keeps live frames coming like a look tween does; so does the clearing while it changes.
  let followUntil = 0;
  const following = () => performance.now() < followUntil;
  const tweens = { ...looks, tweening: () => looks.tweening() || keepOut.moving() || clearMoving() || following(), fast: () => clearMoving() || following() };
  const watchdog = createEngineWatchdog({ onDegrade: options.onDegrade, onRetry: options.onRetry, slowFrames: WALLPAPER_DRIFT_SLOW_KEYFRAMES });
  // Site copy: what the print costs the main thread (draw calls and the copy to a layer), for the page's measurements.
  const stats = ((globalThis as { __siteWallStats?: { draws: number; drawMs: number; copyMs: number } }).__siteWallStats ??= { draws: 0, drawMs: 0, copyMs: 0 });
  const render = ({ flow, looks: l }: DriftFrame) => {
    if (!renderer.drawable()) return false;
    const started = performance.now();
    const current = box();
    const geometry = measureWallpaperFrame(current, "drift", keepOut.current(performance.now()), renderer.pixelRatio());
    const col: DriftColumn = [l.colL, l.colR, l.colT, l.colOn];
    // A still print (reduced motion, a slow GPU) shows the clearing in register.
    const move = controller?.animates() ? clearMove(performance.now()) : 0;
    renderer.draw({
      ...geometry, timeMs: 0, dayPhase: wallpaperDayPhase(new Date()), seed: options.seed,
      print: {
        css: [current.width, current.height], flow, lift: l.lift + l.misPulse + move * 0.8, pulse: l.gain,
        clear: [0, 0, clear.amount, move], clearFrom: clear.from, drop: [l.dropX, l.dropY, l.dropP, l.dropS], col,
        contentRect2: wallpaperContentRectUniform(contentRect2, current, geometry),
      },
    });
    stats.draws += 1;
    stats.drawMs += performance.now() - started;
    return true;
  };
  const controller = drawLayers && createDriftController({
    layers: { ...drawLayers, present: (layer) => { const started = performance.now(); drawLayers.present(layer); stats.copyMs += performance.now() - started; if (layer === 0) options.onDrawn(); } },
    looks: tweens,
    render,
    timeKeyframe: (draw) => watchdog.time(draw),
    geometry: () => {
      const current = box();
      const keep = keepOut.current(performance.now());
      return { size: [current.width, current.height], keep: keep ? [keep.x - current.left, keep.y - current.top, keep.width, keep.height] : [] };
    },
  });
  const owns = () => controller !== null && scene && renderer.motion() === "drift" && !options.held();
  const sync = (state: WallpaperScheduleState) => {
    if (!controller || !owns()) return;
    controller.setHost(wallpaperDriftHost(state));
    controller.setHidden(wallpaperDriftHidden(state));
  };
  // The column in the canvas's CSS px; recomputed from the client rect when the canvas moves.
  const columnTarget = (): DriftColumn | null => {
    if (!column) return null;
    const current = box();
    return [column.x - current.left, column.x + column.width - current.left, column.y - current.top, 1];
  };

  return {
    owns,
    shown(hasScene, state) {
      scene = hasScene;
      if (!controller) return;
      if (!owns()) { controller.deactivate(); watchdog.reset(); return; }
      sync(state);
      controller.activate();
    },
    handoff(state, seeded) {
      if (!controller || !owns()) return;
      sync(state);
      controller.activate(seeded);
    },
    sync,
    refresh() {
      if (!controller || !owns()) return;
      if (!controller.column(columnTarget(), false)) controller.refresh();
    },
    repaint() {
      controller?.repaint();
    },
    setColumn(rect) {
      column = rect;
      controller?.column(columnTarget(), true);
    },
    setContentRect2(rect) {
      // Like the content rect: a moved composer is picked up at the next keyframe; one appearing or going redraws.
      const appeared = (contentRect2 === null) !== (rect === null);
      contentRect2 = rect;
      if (appeared && owns()) controller?.refresh();
    },
    follow() {
      followUntil = performance.now() + 120;
      if (controller && owns()) { controller.wake(); controller.flush(); }
    },
    setClear(next) {
      const amount = Math.min(1, Math.max(0, next.amount));
      const moved = Math.abs(amount - clear.amount) >= 0.0005;
      if (!moved && four(next.from, clear.from)) return;
      const now = performance.now();
      if (moved) { clear.move = Math.min(1, clearMove(now) + Math.abs(amount - clear.amount) * 2.2); clear.at = now; } else followUntil = now + 120;
      Object.assign(clear, { amount, from: next.from });
      if (controller && owns()) { controller.wake(); controller.flush(); }
    },
    event(kind) {
      if (owns()) controller?.event(kind);
    },
    setupCard(from, to, beat) {
      if (!controller || !owns()) return;
      const moved = from !== null && keepOut.move(from, to, performance.now());
      // A static print or a hidden window draws the card where it is now.
      if (!controller.animates()) keepOut.clear();
      if (beat) controller.event("focus");
      else if (moved) controller.wake();
    },
    debug: () => controller?.debug() ?? null,
    dispose() {
      watchdog.dispose();
      controller?.deactivate();
      controller?.dispose();
    },
  };
}
