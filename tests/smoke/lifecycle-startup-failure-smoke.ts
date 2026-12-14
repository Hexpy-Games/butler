// The built startup window, failed: Open log, Quit, then Try again as the primary last; Quit and Escape ask to quit.
// Run `bun run packages/butler-app/client/ui/scripts/lifecycle-window-build.ts` after changing its inputs.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { lifecycleCopy } from "../../packages/butler-i18n/src/lifecycle.ts";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";

const url = pathToFileURL(resolve("packages/butler-app/client/ui/lifecycle-assets/lifecycle.html")).href;
const browser = await launchSmokeBrowser();
try {
  for (const locale of ["ko", "en"] as const) {
    const page = await browser.newPage({ viewport: { width: 296, height: 400 } });
    await page.addInitScript(() => {
      const actions: string[] = [];
      Object.assign(window, { lifecycleActions: actions, butlerLifecycle: {
        state: async () => ({}), action: (action: string) => actions.push(action), onState() {}, painted() {},
      } });
    });
    await page.goto(`${url}?kind=startup&state=error&failedStage=service&locale=${locale}`);
    const action = lifecycleCopy[locale].action;
    const quit = page.getByRole("button", { name: action.quit, exact: true });
    await quit.waitFor();
    assert.deepEqual(await page.locator('[data-slot="actions"] button:visible').allTextContents(),
      [action.openLog, action.quit, action.retry], "secondary actions first, the primary last");
    await quit.click();
    await page.keyboard.press("Escape");
    assert.deepEqual(await page.evaluate(() => (window as unknown as { lifecycleActions: string[] }).lifecycleActions), ["quit", "quit"]);
    await page.close();
  }
  console.log(JSON.stringify({ ok: true, service: "lifecycle-startup-failure-smoke", checks: ["quit-action-order", "quit-and-escape"] }));
} finally {
  await browser.close();
}
