import mdx from "@astrojs/mdx";
import react from "@astrojs/react";
import sitemap from "@astrojs/sitemap";
import type { AstroIntegration } from "astro";
import { defineConfig } from "astro/config";
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { resolveDeployTarget } from "./scripts/deploy-target";
import { syntaxRoleTransformer, syntaxTheme } from "./src/ds/lib/highlight";
import { inSitemap } from "./src/site/redirects";

// Root of the GitHub Pages custom domain (butler.hexpy.games; SITE_DOMAIN,
// SITE_URL and SITE_BASE override). `/` and the old /docs/ URLs are redirect
// pages into the manual at /help/; /ds/ (the DS Viewer) is added after the
// build by scripts/build-ds.ts.
const { domain, site, base } = resolveDeployTarget();
const version = readFileSync(new URL("../../VERSION", import.meta.url), "utf8").trim();

// The intro and feature pages (src/home) draw their screens with the app's own design system, so they follow the
// app as it is. `@/` is the app UI's source root, as in the app's own build.
const appSrc = fileURLToPath(new URL("../butler-app/client/ui/src", import.meta.url));
const appDs = `${appSrc}/libs/design-system`;
const appRequire = createRequire(new URL("../butler-app/client/ui/package.json", import.meta.url));

/** dist/CNAME for the custom domain, from the same setting as the site URL. */
function cname(): AstroIntegration {
  return {
    name: "butler-cname",
    hooks: {
      "astro:build:done": ({ dir }) => writeFileSync(new URL("CNAME", dir), `${domain}\n`),
    },
  };
}

export default defineConfig({
  site,
  base,
  trailingSlash: "always",
  i18n: {
    defaultLocale: "ko",
    locales: ["ko", "en"],
    routing: { prefixDefaultLocale: false },
  },
  integrations: [react(), mdx(), sitemap({ filter: (page) => inSitemap(page, base), i18n: { defaultLocale: "ko", locales: { ko: "ko", en: "en" } } }), cname()],
  vite: {
    define: { "import.meta.env.BUTLER_VERSION": JSON.stringify(version) },
    resolve: {
      dedupe: ["react", "react-dom"],
      alias: [
        { find: /^@\/butler-ds\/(.+)$/, replacement: `${appDs}/$1` },
        { find: "@/butler-ds", replacement: `${appDs}/index.ts` },
        { find: /^@\//, replacement: `${appSrc}/` },
        { find: /^recharts$/, replacement: appRequire.resolve("recharts") },
      ],
    },
  },
  markdown: {
    shikiConfig: { theme: syntaxTheme, transformers: [syntaxRoleTransformer] },
  },
});
