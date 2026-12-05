// Round 18: the site's own copy of the app's wallpaper renderer, cut down to the riso
// print (plus the image module the engine falls back to). The print's shaders here take the site's "clear the centre"
// control (`u_clear`); the app's design system is not touched.
import { defineWallpaperModule } from "../manifest";
import imageManifest from "./butler.image/wallpaper.json";
import imageFragment from "./butler.image/shader.frag?raw";
import risoPrintDensity from "./butler.riso-print/density.frag?raw";
import risoPrintFragment from "./butler.riso-print/print.frag?raw";
import risoPrintManifest from "./butler.riso-print/wallpaper.json";

/** The riso print (v9): a quarter-resolution density pass shapes the ink, the print pass screens it in three inks. */
export const RISO_PRINT_WALLPAPER = defineWallpaperModule({ manifest: risoPrintManifest, fragment: risoPrintFragment, density: risoPrintDensity });
/** Draws `image` sources and the neutral field; also what a failed module falls back to here. */
export const WALLPAPER_IMAGE_MODULE = defineWallpaperModule({ manifest: imageManifest, fragment: imageFragment });

export const BUILTIN_WALLPAPER_MODULES = [RISO_PRINT_WALLPAPER] as const;
