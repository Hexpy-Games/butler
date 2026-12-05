import { wallpaperHexToRgb } from "./color";
import type { ResolvedWallpaperValues, WallpaperManifest, WallpaperModule, WallpaperParamSpec } from "./types";

export type WallpaperPrecision = "highp" | "mediump";

export type WallpaperUniformValue =
  | { name: string; type: "float"; value: number }
  | { name: string; type: "int"; value: number }
  | { name: string; type: "vec2"; value: [number, number] }
  | { name: string; type: "vec3"; value: [number, number, number] }
  | { name: string; type: "vec4"; value: [number, number, number, number] }
  | { name: string; type: "vec3[]"; value: number[] };

/** The engine uniforms of contract v1, in prelude order. */
export const WALLPAPER_ENGINE_UNIFORMS = [
  "uniform vec2 u_resolution;",
  "uniform float u_pixelRatio;",
  "uniform float u_time;",
  "uniform float u_dark;",
  "uniform float u_dayPhase;",
  "uniform float u_seed;",
  "uniform sampler2D u_noiseTexture;",
  "uniform sampler2D u_image;",
  "uniform float u_hasImage;",
  "uniform float u_imageAspectRatio;",
  "uniform vec4 u_contentRect;",
] as const;

/** Full-screen triangle; no vertex buffers. */
export const WALLPAPER_VERTEX_SHADER = [
  "#version 300 es",
  "void main(){vec2 p=vec2(float((gl_VertexID<<1)&2),float(gl_VertexID&2));gl_Position=vec4(p*2.-1.,0.,1.);}",
].join("\n");

function uniformName(spec: WallpaperParamSpec): string {
  return `p_${spec.key}`;
}

function declaration(spec: WallpaperParamSpec): string {
  switch (spec.type) {
    case "number":
    case "boolean":
      return `uniform float ${uniformName(spec)};`;
    case "enum":
      return `uniform int ${uniformName(spec)};`;
    case "color":
      return `uniform vec3 ${uniformName(spec)};`;
    case "palette":
      return `uniform vec3 ${uniformName(spec)}[${spec.size}];`;
  }
}

/** number/boolean → float, enum → int (option index), color → vec3, palette → vec3[size]. */
export function wallpaperParamDeclarations(manifest: WallpaperManifest): string {
  return manifest.params.map(declaration).join("\n");
}

function uniformValue(spec: WallpaperParamSpec, values: ResolvedWallpaperValues): WallpaperUniformValue {
  const name = uniformName(spec);
  const value = values[spec.key] ?? spec.default;
  switch (spec.type) {
    case "number":
      return { name, type: "float", value: value as number };
    case "boolean":
      return { name, type: "float", value: value ? 1 : 0 };
    case "enum":
      return { name, type: "int", value: Math.max(0, spec.options.indexOf(value as string)) };
    case "color":
      return { name, type: "vec3", value: wallpaperHexToRgb(value as string) };
    case "palette":
      return { name, type: "vec3[]", value: (value as readonly string[]).flatMap(wallpaperHexToRgb) };
  }
}

/** Uniform uploads for resolved parameter values (colors as sRGB 0..1). */
export function wallpaperParamUniforms(manifest: WallpaperManifest, values: ResolvedWallpaperValues): WallpaperUniformValue[] {
  return manifest.params.map((spec) => uniformValue(spec, values));
}

/** What a two-pass module's `overlay.frag` reads besides the prelude: `shader.frag`'s cached output. */
export const WALLPAPER_BASE_UNIFORM = "uniform sampler2D u_base;";

/**
 * Engine uniforms of print modules (`density: true`), in both passes: the canvas's CSS size, the drift state
 * (flow clock, plate lift, dot-gain pulse, the new-chat drop), the composer keep-out (like `u_contentRect`)
 * and the message column `(left, right, top, on)` in CSS px.
 */
export const WALLPAPER_PRINT_UNIFORMS = [
  "uniform vec2 u_css;",
  "uniform float u_flow;",
  "uniform float u_lift;",
  "uniform float u_pulse;",
  "uniform vec4 u_drop;",
  "uniform vec4 u_contentRect2;",
  "uniform vec4 u_col;",
  // The type plate (a coverage mask over the canvas, top-left origin) and how far it has printed: colour plates, key plate.
  "uniform sampler2D u_type;",
  "uniform vec2 u_typeInk;",
  // Site copy: the ink leaves the sheet (-, -, amount 0..1, motion 0..1).
  "uniform vec4 u_clear;",
  // Where the clearing starts: the clear paper the words already have (centre x y, half extents; CSS px).
  "uniform vec4 u_clearFrom;",
] as const;
/** What a print module's main pass reads besides those: the density pass's output. */
export const WALLPAPER_DENSITY_UNIFORM = "uniform sampler2D u_density;";

function fragmentSource(module: WallpaperModule, precision: WallpaperPrecision, extra: readonly string[], body: string): string {
  const params = wallpaperParamDeclarations(module.manifest);
  return [
    "#version 300 es",
    `precision ${precision} float;`,
    "out vec4 fragColor;",
    ...WALLPAPER_ENGINE_UNIFORMS,
    ...extra,
    ...(params ? [params] : []),
    "#line 1",
    body,
  ].join("\n");
}

/** Engine prelude + param uniforms + the module body; `#line 1` maps errors to shader.frag lines. */
export function buildWallpaperFragmentSource(module: WallpaperModule, precision: WallpaperPrecision): string {
  const extra = module.manifest.density ? [...WALLPAPER_PRINT_UNIFORMS, WALLPAPER_DENSITY_UNIFORM] : [];
  return fragmentSource(module, precision, extra, module.fragment);
}

/** A print module's density pass: the prelude, the print uniforms, param uniforms and `density.frag`; null for other modules. */
export function buildWallpaperDensitySource(module: WallpaperModule, precision: WallpaperPrecision): string | null {
  return module.manifest.density && module.density !== undefined ? fragmentSource(module, precision, WALLPAPER_PRINT_UNIFORMS, module.density) : null;
}

/** A two-pass module's per-frame pass: the prelude, `u_base`, param uniforms and `overlay.frag`; null for single-pass modules. */
export function buildWallpaperOverlaySource(module: WallpaperModule, precision: WallpaperPrecision): string | null {
  return module.manifest.overlay && module.overlay !== undefined ? fragmentSource(module, precision, [WALLPAPER_BASE_UNIFORM], module.overlay) : null;
}
