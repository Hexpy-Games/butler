import type { ElectronPage } from "./electron-page-cdp";

/** The list is beside the screen or floating over it; the general chat and full pages stand without it. */
export async function showList(page: ElectronPage): Promise<void> {
  const shown = `['leftOpen','leftPeek'].some(name => document.querySelector('[data-test-class="mac-window"]').dataset[name] === 'true')`;
  if (!await page.expression<boolean>(shown)) await page.clickSelector('[data-test-class="chrome-floating-toggle-layer"] button');
  await until(() => page.expression<boolean>(shown), "the list is on screen");
}

/** Opens a conversation from the list, once its row has slid into place. */
export async function openListRow(page: ElectronPage, title: string): Promise<void> {
  await page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="app-sidebar"]')));
  await showList(page);
  const row = `[data-test-class="app-sidebar"] [data-test-class~="tree-row"][aria-label=${JSON.stringify(title)}]`;
  await until(() => page.clickSelector(row).then(() => true, () => false), `${title} in the list`);
}

/** What the pointer carries opens the folded list at the window's left edge; `row` is then in place under it. */
export async function carryToList(page: ElectronPage, y: number, row: string, move = page.dragPointer): Promise<void> {
  await move(2, y);
  await until(() => page.expression<boolean>(`(() => { const n = document.querySelector(${JSON.stringify(row)}), r = n?.getBoundingClientRect();
    return Boolean(r) && n.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })()`), "the carried item opens the list");
}

/** The browser page's way back to a conversation, at the head of its title bar, once the page is up. */
export async function pressHubConversation(page: ElectronPage): Promise<void> {
  await until(() => page.clickSelector('[data-slot="titlebar-leading"] button').then(() => true, () => false), "the browser page's conversation button");
}

async function until(done: () => Promise<boolean>, label: string): Promise<void> {
  for (const deadline = Date.now() + 30_000; !await done();) {
    if (Date.now() > deadline) throw new Error(`Timed out: ${label}`);
    await new Promise(resolve => setTimeout(resolve, 100));
  }
}
