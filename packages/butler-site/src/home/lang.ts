// The intro and feature pages are written once and built twice: Korean at /, English under /en/. A page's route is
// `[...lang]`, so its text is picked with `pick(lang)` while the page is built. The screens are script-only islands
// (they never render on the server), so they read the language of the page they run in: `L(ko, en)`.
export type Lang = "ko" | "en";

/** `getStaticPaths` for a `[...lang]` page: `/…` and `/en/…`. */
export const langPaths = () => [{ params: { lang: undefined } }, { params: { lang: "en" } }];
export const langOf = (param: string | undefined): Lang => (param === "en" ? "en" : "ko");
export const pick = (lang: Lang) => <T,>(ko: T, en: T): T => (lang === "en" ? en : ko);

/** In the browser: whether the page is the English one. */
export const EN = typeof document !== "undefined" && document.documentElement.lang.toLowerCase().startsWith("en");
/** In a screen: the Korean or the English value, by the page's language. */
export const L = <T,>(ko: T, en: T): T => (EN ? en : ko);
