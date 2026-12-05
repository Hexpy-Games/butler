import type { WallpaperEventKind } from "./drift";
import type { WallpaperIntroTimeline } from "./intro/introTimeline";
import type { WallpaperScene } from "./registry";
import type { WallpaperContentRect, WallpaperError, WallpaperImageLoader, WallpaperMotion } from "./types";

/** Site copy: how far the ink has left the sheet (driven by the page's scroll). */
export interface WallpaperClear {
  /** 0: the print as it is. 1: bare paper. */
  amount: number;
  /** The clear paper the clearing grows from (canvas CSS px): centre x, centre y, half-width, half-height. */
  from: readonly [number, number, number, number];
}

export interface WallpaperEngine {
  /** Site copy: how far the ink has left the sheet (`u_clear`); a change draws live frames until it rests. */
  setClear(clear: WallpaperClear): void;
  setScene(scene: WallpaperScene | null): void;
  setMotion(motion: WallpaperMotion, pauseOnBattery: boolean): void;
  /** The main content area (client CSS px) for `u_contentRect`; null when unknown. */
  setContentRect(rect: WallpaperContentRect | null): void;
  /** A second, softer keep-out (client CSS px; the composer) for print modules (`u_contentRect2`). */
  setContentRect2(rect: WallpaperContentRect | null): void;
  /** The message column (client CSS px) print modules keep their ink out of (`u_col`); eases over 300 ms. */
  setColumnRect(rect: WallpaperContentRect | null): void;
  /** The type plate print modules print over their ink (a canvas the size of this one); null clears it. */
  setTypePlate(source: TexImageSource | null): void;
  /** Fires a drift event (focus, new chat, thinking, done); other modules ignore it. */
  event(kind: WallpaperEventKind): void;
  /** The first-run intro holds the canvas until its timeline hands off; null lets go at once. */
  setIntro(timeline: WallpaperIntroTimeline | null): void;
  dispose(): void;
}

/** What a wallpaper engine takes besides its canvas. */
export interface WallpaperEngineOptions {
  onError: (error: WallpaperError) => void;
  /** Loads image assets; without it, image sources fall back to the default module. */
  imageLoader?: WallpaperImageLoader;
  /** Sibling canvas the crossfade freezes the previous frame on; no crossfade without it. */
  overlay?: HTMLCanvasElement | null;
  /** The two display layers drift modules crossfade on; without them drift modules hold still frames. */
  driftLayers?: { base: HTMLCanvasElement; top: HTMLCanvasElement } | null;
  /** A see-through canvas for `transparent` modules; fixed for the canvas's life. */
  transparent?: boolean;
  /** A first-run intro to play on this canvas from its first frame. */
  intro?: WallpaperIntroTimeline | null;
  /** Decodes image bytes; defaults to `createImageBitmap` (tests inject a fake). */
  decode?: (blob: Blob) => Promise<ImageBitmap>;
}
