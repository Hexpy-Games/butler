/** Settings is the App's second window: these reach it, and close it as its window button does. */
import type { Page } from "playwright";
import { electronPage, type ElectronPage } from "./electron-page-cdp";

const address = "app://butler/index.html?window=settings";

export const settingsWindowPage = (debugPort: number): Promise<ElectronPage> => electronPage(debugPort, address);

/** A published baseline from before the settings window opens settings inside its main page. */
export async function openedSettings(page: ElectronPage, debugPort: number, allowInPage = true): Promise<ElectronPage> {
  if (!allowInPage) return settingsWindowPage(debugPort);
  const inPage = page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="settings-navigation-scroll"]'))).then(() => page);
  return Promise.any([inPage, settingsWindowPage(debugPort)]);
}

export async function closeSettingsWindow(debugPort: number, settings: ElectronPage): Promise<void> {
  await settings.expression("setTimeout(() => window.close(), 0)");
  const open = () => fetch(`http://127.0.0.1:${debugPort}/json/list`).then(r => r.json())
    .then((targets: Array<{ url?: string }>) => targets.some(target => target.url?.startsWith(address)));
  for (const deadline = Date.now() + 10_000; await open();) {
    if (Date.now() > deadline) throw new Error("The settings window did not close.");
    await new Promise(done => setTimeout(done, 50));
  }
  settings.close();
}

/** Presses 설정 in the App's main window; for smokes that hold the App as Playwright pages. */
export async function openSettingsPage(page: Page, name = "설정"): Promise<Page> {
  const opened = page.context().waitForEvent("page");
  await page.getByRole("button", { name, exact: true }).click();
  const settings = await opened;
  await settings.locator('[data-test-class~="settings-window"]').waitFor();
  return settings;
}
