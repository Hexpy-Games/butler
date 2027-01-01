/** The real standalone hub starts and replaces its last tab with a library DOM page. */
import { smokeCapture } from "./smoke-capture.ts";
import { strict as assert } from "node:assert";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { browserAgentApp, waitBrowser } from "./browser-agent-app";
import type { ElectronPage } from "./electron-page-cdp";
import { shellReady } from "./browser-shell-acceptance";

type FixtureVisit = { url: string; title: string };

export async function newTabHub(app: Awaited<ReturnType<typeof browserAgentApp>>, visits: readonly FixtureVisit[]) {
  for (const locale of ["ko", "en"]) for (const theme of ["light", "dark"]) {
    await app.gateway.api("/settings", { method: "PATCH", body: JSON.stringify({ language: locale, appearance_theme: theme }) });
    await app.page.reload(); await shellReady(app, locale);
    await app.click(locale === "ko" ? "브라우저" : "Browser");
    // Re-entry with an existing blank tab also focuses the address.
    await waitBrowser(() => app.page.expression("document.activeElement?.closest('[data-slot=address-field]') !== null"), "new-tab address focus");
    const before = await app.call<{ tabs: Array<{ id: string; url: string }> }>("state");
    assert.equal(before.tabs.length, 1); assert.equal(before.tabs[0]!.url, "");
    await assertNewTabContent(app.page, locale);
    assert.equal(await app.page.expression("getComputedStyle(document.querySelector('[data-slot=browser-pane]')).outlineStyle"), "none");
    assert.equal(await app.page.expression("document.querySelector('[data-slot=page-card]').getAttribute('data-holder')"), "none");
    await newTabShot(app, `${locale}-${theme}-1440-newtab`);
    await closeHoveredTab(app, locale === "ko" ? "탭 닫기" : "Close tab");
    await waitBrowser(async () => {
      const state = await app.call<{ tabs: Array<{ id: string; url: string }> }>("state");
      return state.tabs.length === 1 && state.tabs[0]!.id !== before.tabs[0]!.id && state.tabs[0]!.url === "";
    }, "last tab replaced once");
    await waitBrowser(() => app.page.expression("document.activeElement?.closest('[data-slot=address-field]') !== null"), "replacement address focus");
    await assertNewTabContent(app.page, locale);
    await newTabShot(app, `${locale}-${theme}-1440-last-tab-closed`);
  }
  await populatedNewTab(app.page, app.gateway, visits, () => newTabShot(app, "en-dark-newtab-populated"));
}

/**
 * The close button shows only while its tab is hovered (TabStrip), as a user sees it. Keep the pointer on the tab
 * until the button shows, then move and click in one sequence: the desktop's own pointer events reach the window
 * too and can take the hover away in between.
 */
async function closeHoveredTab(app: Awaited<ReturnType<typeof browserAgentApp>>, label: string) {
  const close = `[...document.querySelectorAll('button,[role="button"]')].find(e=>e.getAttribute('aria-label')===${JSON.stringify(label)})`;
  let point = { x: 0, y: 0 };
  await waitBrowser(async () => {
    // Read each time: the tab moves while the list beside the last screen folds away.
    point = await app.page.expression<{ x: number; y: number }>(`(() => {
      const box=${close}.getBoundingClientRect();return {x:box.x+box.width/2,y:box.y+box.height/2};
    })()`);
    await app.page.movePointer(point.x, point.y);
    return app.page.expression<boolean>(`(() => {
      const node=${close};
      for (let parent=node;parent;parent=parent.parentElement) if (parent.getAnimations().some(a=>a.playState==='running' && a.effect?.getComputedTiming().iterations!==Infinity)) return false;
      return node.contains(document.elementFromPoint(${point.x},${point.y}));
    })()`);
  }, "close button shown on hover");
  await app.page.movePointer(point.x, point.y);
  await app.page.pointerDown(point.x, point.y);
  await app.page.pointerUp(point.x, point.y);
}

async function newTabShot(app: Awaited<ReturnType<typeof browserAgentApp>>, name: string) {
  if (!smokeCapture) return;
  // A DOM new-tab page has no loaded native document whose animation frame we can await.
  const evidence = process.env.BUTLER_BROWSER_EVIDENCE; assert.ok(evidence);
  const capture = process.env.BUTLER_WINDOW_CAPTURE_EXECUTABLE; assert.ok(capture);
  await app.page.movePointer(900, 24);
  const source = await app.main<string>(`(() => {
    process.getBuiltinModule('module').createRequire(process.cwd() + '/packages/butler-app/client/electron/package.json')('electron').app.focus({steal:true});
    ${app.win}.show(); ${app.win}.focus(); ${app.win}.moveTop();
    return ${app.win}.getMediaSourceId();
  })()`);
  await app.page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
  writeFileSync(join(evidence, `${name}-renderer.png`), await app.page.screenshot());
  const result = Bun.spawnSync([capture, source.split(":")[1]!, join(evidence, `${name}.png`)]);
  assert.equal(result.exitCode, 0, result.stderr.toString());
}

/** Inspect the page content, excluding toolbar bookmark buttons and overlays. */
export async function assertNewTabContent(page: ElectronPage, locale: string, populated = false, continueTitles?: string[]) {
  const emptyCopy = JSON.stringify(locale === "ko" ? "항목 없음" : "No items");
  const continueCopy = JSON.stringify(locale === "ko" ? "이어서 보기" : "Continue");
  const read = () => page.expression<{ tiles: string[]; recent: string[]; sections: number; empty: boolean }>(`(() => {
    const start = document.querySelector('[data-slot=start-page]');
    const sections = [...(start?.querySelectorAll('[data-slot=start-section]') ?? [])];
    const recent = sections.find(section => section.querySelector('h2')?.textContent === ${continueCopy});
    return {
      tiles: [...(start?.querySelectorAll('[data-slot=start-site-tile]') ?? [])].map(tile => tile.getAttribute('aria-label')),
      recent: [...(recent?.querySelectorAll('[data-slot=start-page-card]') ?? [])].map(card => {
        const name = card.querySelector('button[aria-label]').getAttribute('aria-label');
        return name.slice(0, name.lastIndexOf(', '));
      }),
      sections: sections.length,
      empty: [...(start?.querySelectorAll('p') ?? [])].some(line => line.textContent === ${emptyCopy}),
    };
  })()`);
  const tiles = populated ? ["Loose bookmark", "Work"] : [];
  await waitBrowser(async () => {
    const content = await read();
    if (!populated) return content.empty && content.sections === 0;
    return JSON.stringify(content.tiles) === JSON.stringify(tiles)
      && (!continueTitles || JSON.stringify(content.recent) === JSON.stringify(continueTitles));
  }, "new-tab content loaded");
  const content = await read();
  assert.deepEqual(content.tiles, tiles, "new-tab shortcut tiles in bookmark order");
  if (continueTitles) assert.deepEqual(content.recent, continueTitles, "continue cards newest first");
  if (!populated) {
    assert.equal(content.empty, true, "new tab shows its empty line");
    assert.equal(content.sections, 0, "empty new tab hides all sections");
  }
  assert.equal(await page.expression("!document.querySelector('[data-slot=native-view-slot]:not([data-hidden=true])')"), true, "new tab stays in the DOM rather than displaying a native document");
  const sideways = await page.expression<Array<{ scroll: number; client: number }>>(`(() => {
    const content = document.querySelector('[data-slot=page-card-content]');
    return [...(content?.querySelectorAll('*') ?? [])].filter(node => ['auto', 'scroll'].includes(getComputedStyle(node).overflowX) && node.scrollWidth > node.clientWidth)
      .map(node => ({ scroll: node.scrollWidth, client: node.clientWidth }));
  })()`);
  assert.deepEqual(sideways, [], "new-tab page fits its card: no scroller inside it overflows sideways");
}

/** Seed bookmarks and visit fixture pages through the browser, then restore the empty profile. */
export async function populatedNewTab(
  page: ElectronPage,
  gateway: Awaited<ReturnType<typeof browserAgentApp>>["gateway"],
  visits: readonly FixtureVisit[],
  shot: () => Promise<void>,
) {
  const savedIds: string[] = [];
  const items = [
    { id: "smoke-work", kind: "bookmark", title: "Work bookmark", folder: "Work", capturedAt: "2026-01-01T00:00:00Z" },
    { id: "smoke-loose", kind: "bookmark", title: "Loose bookmark", capturedAt: "2026-01-02T00:00:00Z" },
  ];
  try {
    for (const item of items) {
      const saved = await gateway.api<{ id: string }>("/library", { method: "POST", body: JSON.stringify({ ...item, url: `https://example.com/${item.id}`, site: "example.com" }) });
      savedIds.push(saved.id);
    }
    await reloadNewTab(page);
    const tab = await page.expression<string>('window.butlerBrowser.call("state").then(state => state.activeId)');
    for (const visit of visits) {
      await page.expression(`window.butlerBrowser.call("navigate", ${JSON.stringify({ id: tab, value: visit.url })})`);
      await waitBrowser(async () => {
        const history = await gateway.api<{ items: FixtureVisit[] }>("/browser-history/recent-pages");
        return history.items.some(item => item.url === visit.url && item.title === visit.title);
      }, `visit recorded for ${visit.title}`);
    }
    await page.expression(`window.butlerBrowser.call("close", ${JSON.stringify({ id: tab })})`);
    await assertNewTabContent(page, "en", true, visits.map(visit => visit.title).reverse());
    await shot();
  } finally {
    for (const id of savedIds) await gateway.api(`/library/${id}`, { method: "DELETE" });
    for (const { url } of visits) await gateway.api("/browser-history/delete-url", { method: "POST", body: JSON.stringify({ url }) });
  }
  await reloadNewTab(page);
  await assertNewTabContent(page, "en");
}

async function reloadNewTab(page: ElectronPage) {
  await page.reload();
  await clickSettled(page, '[data-test-class="browser-entry"]');
}

/**
 * Click `selector` once a user could: enabled, hit-testable at its center and not moved by a finite animation.
 * The workspace mounts before the saved layout loads, so after a launch or reload the sidebar slides in.
 */
export async function clickSettled(page: ElectronPage, selector: string) {
  await waitBrowser(() => page.expression(`(() => {
    const node=document.querySelector(${JSON.stringify(selector)});
    if (!node || node.disabled || node.getAttribute('aria-disabled')==='true') return false;
    for (let parent=node;parent;parent=parent.parentElement) {
      if (parent.getAnimations().some(a=>a.playState==='running' && a.timeline instanceof DocumentTimeline && a.effect?.getComputedTiming().iterations!==Infinity)) return false;
    }
    const box=node.getBoundingClientRect();
    return box.width>0 && box.height>0 && node.contains(document.elementFromPoint(box.x+box.width/2,box.y+box.height/2));
  })()`), `${selector} settled`);
  await page.clickSelector(selector);
}
