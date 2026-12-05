/**
 * GitHub Pages has no server redirects, so the old /docs/ URLs are static
 * pages that forward to the manual under /help/ (RedirectPage.astro). The
 * intro pages (/, /features/…) and the manual go in the sitemap.
 */
import { docsRoot } from "./nav";
import { LOCALES } from "./sections";

/** Inline script for a redirect page: meta refresh drops the #anchor of a shared link, this keeps it. */
export function redirectScript(target: string): string {
  return `location.replace(${JSON.stringify(target).replace(/</gu, "\\u003c")} + location.hash);`;
}

/** A manual page (/help/…, /en/help/…). */
export function isManualPage(url: string, base: string): boolean {
  const { pathname } = new URL(url);
  return LOCALES.some((locale) => pathname.startsWith(docsRoot(base, locale)));
}

/** An intro page: the root or a feature page, in either language. */
export function isIntroPage(url: string, base: string): boolean {
  const { pathname } = new URL(url);
  if (!pathname.startsWith(base)) return false;
  return /^(?:en\/)?(?:features\/[^/]+\/)?$/u.test(pathname.slice(base.length));
}

/** Sitemap filter: intro and manual pages, never the legacy redirects. */
export function inSitemap(url: string, base: string): boolean {
  return isIntroPage(url, base) || isManualPage(url, base);
}
