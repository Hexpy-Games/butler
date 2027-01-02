import { strict as assert } from "node:assert";
import { type browserAgentApp, waitBrowser } from "./browser-agent-app";

type App = Awaited<ReturnType<typeof browserAgentApp>>;

/** The rail's place and the list's row that carry the screen's highlight. */
async function sidebarRouteActive(app: App) {
  return app.page.expression<{ places: string[]; rows: string[] }>(`(() => {
    const label = node => (node.getAttribute('aria-label') || node.textContent || '').trim();
    const active = slot => [...document.querySelectorAll(slot + ' [aria-current="page"]')].map(label);
    return { places: active('[data-slot=adaptive-shell-rail]'), rows: active('[data-slot=adaptive-shell-sidebar]') };
  })()`);
}

/** Exactly one place is highlighted, with one row of its list only when a conversation is open there. */
export async function assertSidebarRouteActive(app: App, place: string, row?: string) {
  const expected = { places: [place], rows: row ? [row] : [] };
  let actual = await sidebarRouteActive(app);
  await waitBrowser(async () => { actual = await sidebarRouteActive(app); return Bun.deepEquals(actual, expected); }, `sidebar route ${place}`)
    .catch(() => assert.deepEqual(actual, expected, `sidebar follows ${place}; no stale highlight`));
}
