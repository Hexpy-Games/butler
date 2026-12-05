import { resetWallpaperPaint, signalWallpaperPaint } from "./paintSignal";
import type { WallpaperDrawFrame } from "./glDraw";
import { linkWallpaperModule } from "./glModule";
import { createWallpaperResources, setWallpaperTypePlate } from "./glResources";
import { drawWallpaperScene, type WallpaperDrawScene } from "./glScene";
import { wallpaperParamUniforms, type WallpaperUniformValue } from "./glsl";
import { drawWallpaperIntro } from "./intro/introDraw";
import { WALLPAPER_IMAGE_MODULE } from "./modules";
import type { WallpaperScene } from "./registry";
import type { WallpaperError, WallpaperImageVariant, WallpaperModule, WallpaperModuleMotion, WallpaperPixelRatioMode } from "./types";
import { clearTransparent, wallpaperContextAttributes } from "./glContext";
import { isSoftwareWallpaperRenderer, wallpaperRendererName, wallpaperSoftwareFallbackAllowed } from "./softwareGl";
import { resolveWallpaperValues } from "./values";

export type { WallpaperDrawFrame } from "./glDraw";

export interface WallpaperRenderer {
  /** Picks the scene's programs (linked once per module source) and its uniform values. */
  setScene(scene: WallpaperScene): void;
  /** Uploads a decoded image (mipmapped, edge-clamped); `setScene` again to draw with it. */
  setImage(asset: string, variant: WallpaperImageVariant, bitmap: ImageBitmap): void;
  /** The variant uploaded for an asset; null when it has no texture (never loaded, released or lost). */
  imageVariant(asset: string): WallpaperImageVariant | null;
  /** Deletes the textures of every asset not listed. */
  retainImages(assets: ReadonlySet<string>): void;
  /** Motion of the module actually drawn (the fallback's after a failure, the image module's while an image loads). */
  motion(): WallpaperModuleMotion;
  /** Pixel-ratio mode of the module actually drawn. */
  pixelRatio(): WallpaperPixelRatioMode;
  /** Id of the module actually drawn; null before a scene. */
  drawnModule(): string | null;
  /**
   * The context renders in software (SwiftShader, llvmpipe, …): compositing then
   * reads every frame back on the main thread, so the engine holds still frames.
   */
  softwareRendering(): boolean;
  /** A frame can be drawn now: a module is selected and the context is not lost. */
  drawable(): boolean;
  usesDayPhase(): boolean;
  usesContentRect(): boolean;
  draw(frame: WallpaperDrawFrame): void;
  /** One frame of the first-run ink intro (its own cached programs, the scene tone); false when it could not draw. */
  drawIntro(frame: WallpaperDrawFrame, uniforms: WallpaperUniformValue[]): boolean;
  setTypePlate(source: TexImageSource | null): void; // print modules' type plate (see setWallpaperTypePlate); null clears it
  /** Rebuilds every GPU resource after `webglcontextrestored`; images must be uploaded again. */
  restore(): void;
  /** Frees every GPU object and loses the context (`WEBGL_lose_context`); the canvas cannot host a renderer again. */
  dispose(): void;
}

export interface WallpaperRendererOptions {
  onError: (error: WallpaperError) => void;
  fallback?: WallpaperModule;
  /**
   * A see-through canvas for `transparent` modules, fixed for the canvas's
   * life (context attributes cannot change). A module that fails to link
   * there draws nothing instead of the opaque fallback.
   */
  transparent?: boolean;
}

export function createWallpaperRenderer(
  canvas: HTMLCanvasElement,
  // A GPU or compile failure falls back to Bloom: one pass, no density target.
  { onError, fallback = WALLPAPER_IMAGE_MODULE, transparent = false }: WallpaperRendererOptions,
): WallpaperRenderer | null {
  const gl = canvas.getContext("webgl2", wallpaperContextAttributes(transparent)) as WebGL2RenderingContext | null;
  if (!gl) return null;
  const software = isSoftwareWallpaperRenderer(wallpaperRendererName(gl)) && wallpaperSoftwareFallbackAllowed();
  let resources = createWallpaperResources(gl);
  let scene: WallpaperScene | null = null;
  let active: WallpaperDrawScene | null = null;
  let revision = 0;

  const link = (module: WallpaperModule) => linkWallpaperModule(resources.programs, module, resources.precision);

  const select = () => {
    if (!scene) return;
    const { image, dark } = scene;
    const tone = dark ? "dark" : "light";
    // An image scene without its texture draws the image module's neutral field.
    let module = image && !resources.images.get(image.asset) ? WALLPAPER_IMAGE_MODULE : scene.module;
    let values = module === scene.module ? scene.values : {};
    const first = link(module);
    let result = first.result;
    if (!result.ok) {
      if (first.fresh) onError({ reason: result.stage, module: module.manifest.id, message: result.log });
      // A see-through canvas never shows an opaque stand-in: it stays empty.
      if (transparent) {
        revision += 1;
        active = null;
        return;
      }
      // A broken filter falls back to the plain image; a broken live module to the default.
      module = image ? WALLPAPER_IMAGE_MODULE : fallback;
      values = resolveWallpaperValues(module.manifest, {}, tone);
      result = link(module).result;
    }
    revision += 1;
    active = result.ok
      ? { compiled: result.base, overlay: result.overlay, density: result.density ?? null, module, uniforms: wallpaperParamUniforms(module.manifest, values), dark, image, revision }
      : null;
  };

  const fit = ({ width, height }: WallpaperDrawFrame) => { if (canvas.width !== width) canvas.width = width; if (canvas.height !== height) canvas.height = height; };
  const uses = (flag: "usesDayPhase" | "usesContentRect") => Boolean(active && (active.compiled[flag] || active.overlay?.[flag] || active.density?.[flag]));

  return {
    setScene(next) {
      resetWallpaperPaint(canvas, "pending");
      scene = next;
      select();
    },
    setImage: (asset, variant, bitmap) => resources.images.upload(asset, variant, bitmap),
    imageVariant: (asset) => resources.images.get(asset)?.variant ?? null,
    retainImages: (assets) => resources.images.retain(assets),
    // An empty transparent canvas (its module failed) holds still rather than clearing 20 times a second.
    motion: () => active?.module.manifest.motion ?? (transparent ? "static" : scene?.module.manifest.motion ?? "static"),
    pixelRatio: () => active?.module.manifest.pixelRatio ?? "default",
    drawnModule: () => active?.module.manifest.id ?? null,
    softwareRendering: () => software,
    drawable: () => active !== null && !gl.isContextLost(),
    usesDayPhase: () => uses("usesDayPhase"),
    usesContentRect: () => uses("usesContentRect"),
    draw(frame) {
      if (!active && !transparent) return;
      fit(frame);
      if (transparent) clearTransparent(gl, frame);
      if (active) {
        drawWallpaperScene(gl, resources, active, frame);
        signalWallpaperPaint(canvas, active.module.manifest.id, active.dark ? "dark" : "light");
      }
    },
    drawIntro(frame, uniforms) {
      fit(frame);
      const drawn = drawWallpaperIntro(gl, resources, frame, uniforms);
      if (drawn && scene) signalWallpaperPaint(canvas, scene.module.manifest.id, scene.dark ? "dark" : "light");
      return drawn;
    },
    setTypePlate: (source) => setWallpaperTypePlate(gl, resources, source),
    restore() {
      resources = createWallpaperResources(gl); setWallpaperTypePlate(gl, resources);
      active = null;
      select();
    },
    dispose() {
      resources.programs.dispose();
      resources.images.dispose();
      resources.base.dispose();
      resources.density.dispose();
      gl.deleteTexture(resources.printNoise); gl.deleteTexture(resources.type);
      gl.deleteTexture(resources.noise);
      gl.deleteTexture(resources.image);
      gl.deleteVertexArray(resources.vao);
      active = null;
      // Hand the context back now instead of at garbage collection (browsers cap live contexts).
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
