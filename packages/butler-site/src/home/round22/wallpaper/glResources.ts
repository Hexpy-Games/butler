import { createWallpaperImageGpu, type WallpaperImageGpu } from "./glImage";
import { createWallpaperProgramCache, type WallpaperProgramCache } from "./glProgram";
import { createWallpaperRenderTarget, type WallpaperRenderTarget } from "./glTarget";
import { WALLPAPER_NOISE_SIZE, wallpaperNoiseTexture } from "./noise";
import { WALLPAPER_PRINT_NOISE_SIZE, wallpaperPrintNoiseTexture } from "./glPrint";

/** GPU objects of one context; rebuilt as a whole after a context loss. */
export interface WallpaperGpuResources {
  programs: WallpaperProgramCache;
  noise: WebGLTexture | null;
  /** Neutral 1×1 `u_image` for scenes without an image. */
  image: WebGLTexture | null;
  /** Uploaded images, the filter pre-fit target and the dim pass. */
  images: WallpaperImageGpu;
  /** Cached `shader.frag` output of two-pass modules (their `u_base`). */
  base: WallpaperRenderTarget;
  /** The density pass of print modules (their `u_density`, 1 texel per 4 CSS px, linear). */
  density: WallpaperRenderTarget;
  /** The print modules' own noise (their `u_noiseTexture`). */
  printNoise: WebGLTexture | null;
  /** The type plate of print modules (their `u_type`): a coverage mask, empty (1×1, clear) without a plate. */
  type: WebGLTexture | null;
  /** How far the type plate has printed (`u_typeInk`: colour plates, key plate); the intro animates its own. */
  typeInk: [number, number];
  vao: WebGLVertexArrayObject | null;
  precision: "highp" | "mediump";
}

function texture(gl: WebGL2RenderingContext, size: number, data: Uint8Array, wrap: number): WebGLTexture | null {
  const result = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, result);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, size, size, 0, gl.RGBA, gl.UNSIGNED_BYTE, data);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, wrap);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, wrap);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  return result;
}

export function createWallpaperResources(gl: WebGL2RenderingContext): WallpaperGpuResources {
  const high = gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, gl.HIGH_FLOAT);
  const programs = createWallpaperProgramCache(gl);
  return {
    programs,
    noise: texture(gl, WALLPAPER_NOISE_SIZE, wallpaperNoiseTexture(), gl.REPEAT),
    image: texture(gl, 1, new Uint8Array([128, 128, 128, 255]), gl.CLAMP_TO_EDGE),
    images: createWallpaperImageGpu(gl, programs),
    base: createWallpaperRenderTarget(gl, gl.NEAREST),
    density: createWallpaperRenderTarget(gl, gl.LINEAR),
    printNoise: texture(gl, WALLPAPER_PRINT_NOISE_SIZE, wallpaperPrintNoiseTexture(), gl.REPEAT),
    type: texture(gl, 1, new Uint8Array([0, 0, 0, 0]), gl.CLAMP_TO_EDGE),
    typeInk: [0, 0],
    vao: gl.createVertexArray(),
    precision: high && high.precision > 0 ? "highp" : "mediump",
  };
}

const typePlates = new WeakMap<WebGL2RenderingContext, TexImageSource>();

/**
 * Uploads the type plate of print modules: a canvas the size of the wallpaper's (CSS px, any scale) whose alpha is
 * the type; null clears it. The source is kept per context, so a call without one (after a context restore, which
 * rebuilds the resources) uploads it again.
 */
export function setWallpaperTypePlate(gl: WebGL2RenderingContext, resources: WallpaperGpuResources, source?: TexImageSource | null) {
  if (source) typePlates.set(gl, source);
  else if (source === null) typePlates.delete(gl);
  const plate = typePlates.get(gl) ?? null;
  resources.typeInk = plate ? [1, 1] : [0, 0];
  if (gl.isContextLost()) return;
  gl.bindTexture(gl.TEXTURE_2D, resources.type);
  if (plate) gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, plate);
  else gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 0]));
}
