/** Drives the one-question screens of the first run in a Playwright page. */
import { strict as assert } from "node:assert";
import type { Page } from "playwright";
import type { getAppCopy } from "../../packages/butler-i18n/src/index";

export type FirstRunCopy = ReturnType<typeof getAppCopy>["firstRun"];

export const atScreen = (page: Page, step: string) => page.locator(`[data-first-run-screen="${step}"]`).waitFor();

/** The question on show, never the copy that is still leaving. */
export const question = (page: Page) => page.locator('[data-test-class="setup-wizard-content"]:not([inert] *)');

export const answer = (page: Page, title: string) => question(page).getByText(title, { exact: true }).click();

export const press = (page: Page, name: string) => question(page).getByRole("button", { name, exact: true }).click();

/** Welcome to consent; run setup again, renewal and a declined consent ask for no name. */
export async function passWelcome(page: Page, copy: FirstRunCopy, name: string) {
  await atScreen(page, "welcome");
  const field = page.locator("#first-run-name");
  if (await field.count()) await field.fill(name);
  await press(page, copy.start);
}

/** From consent: a first run asks for the memory model, a renewal goes to the AI list. */
export async function agreeToConsent(page: Page, copy: FirstRunCopy, onMemory?: () => Promise<void>) {
  await atScreen(page, "consent");
  await press(page, copy.agree);
  const memory = page.locator('[data-first-run-screen="memory"]');
  await Promise.race([memory.waitFor(), page.locator("#first-run-connect-title").waitFor()]);
  if (await memory.count()) {
    assert.equal(await question(page).getByRole("radio", { checked: true }).count(), 0, "no memory choice is preselected");
    assert.equal(await question(page).getByRole("button", { name: copy.next, exact: true }).count(), 0, "a choice moves on by itself");
    await onMemory?.();
    await page.locator('[data-memory-choice="off"]').click();
  }
  await page.locator("#first-run-connect-title").waitFor();
}

export async function skipImport(page: Page, copy: FirstRunCopy) {
  await atScreen(page, "import");
  await page.locator("#first-run-agents-title, #first-run-agents-done-title").first().waitFor();
  await press(page, copy.import.skip);
}

/** From profile building to the last screen, answering everything or skipping at the fork. */
export async function walkToReady(page: Page, copy: FirstRunCopy, { learn, setUp }: { learn: boolean; setUp: boolean }) {
  await atScreen(page, "learn");
  await answer(page, learn ? copy.learnYes : copy.learnNo);
  await atScreen(page, "place");
  await answer(page, copy.placeLater);
  await atScreen(page, "fork");
  await answer(page, setUp ? copy.forkSetUp.title : copy.forkSkip.title);
  if (setUp) {
    await atScreen(page, "tone");
    await press(page, copy.next);
  }
  await atScreen(page, "ready");
}
