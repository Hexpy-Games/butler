// robots.txt: every crawler may read the whole site; the sitemap lists the intro pages and the manual.
import type { APIRoute } from "astro";

export const GET: APIRoute = ({ site }) => {
  const origin = site ?? new URL("https://butler.hexpy.games");
  const sitemap = new URL(`${import.meta.env.BASE_URL.replace(/\/?$/u, "/")}sitemap-index.xml`, origin).href;
  return new Response(`User-agent: *\nAllow: /\n\nSitemap: ${sitemap}\n`, { headers: { "content-type": "text/plain; charset=utf-8" } });
};
