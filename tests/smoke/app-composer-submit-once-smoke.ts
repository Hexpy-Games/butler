import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { chromium, firefox, webkit } from "playwright";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { smokeBrowserArgs } from "../support/smoke-browser.ts";
import { appCopy } from "../../packages/butler-app/client/ui/src/app/copy.ts";
import type { SessionQueueView } from "../../packages/butler-app/client/ui/src/app/types.ts";

let release = () => {};
let started = () => {};
let held: Promise<void>;
let heldStarted: Promise<void>;
const server = await createNativeAppServer({
  uiRoot: resolve("packages/butler-app/client/ui/dist"),
  config: { user: { name: "Smoke", language: "en" } },
  stubReply: async (call) => {
    if (JSON.stringify(call.messages).includes("Hold this turn")) {
      started();
      await held;
    }
    return "Complete stub answer.";
  },
});
const engines = { chromium, firefox, webkit };
const names = process.env.BUTLER_SMOKE_BROWSER ? [process.env.BUTLER_SMOKE_BROWSER] : Object.keys(engines);

try {
  for (const name of names) {
    held = new Promise<void>(r => { release = r; });
    heldStarted = new Promise<void>(r => { started = r; });
    const engine = engines[name as keyof typeof engines];
    assert(engine, `Unknown smoke browser: ${name}`);
    const browser = await engine.launch({ headless: true, args: engine === chromium ? smokeBrowserArgs() : [] });
    try {
      const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
      await server.signIn(page);
      const busyProbe = `Busy probe ${engine.name()}`;
      await page.goto(server.url);
      await page.locator('[data-slot="composer-compact-preview"]').click();
      const editor = page.locator('[contenteditable="true"]');

      await editor.focus();
      await editor.fill("Hold this turn");
      await editor.press("Control+Enter");
      await heldStarted;
      await page.getByRole("button", { name: appCopy.composer.stop, exact: true }).waitFor();
      await editor.fill(busyProbe);
      let busyRequests = 0;
      let chatId: string | undefined;
      const { promise, resolve: releaseRequests } = Promise.withResolvers<void>();
      await page.route("**/messages", async (route) => {
        const request = route.request();
        if (request.method() === "POST" && request.postData()?.includes(busyProbe)) {
          busyRequests += 1;
          chatId = request.postDataJSON().chat_id;
          await promise;
        }
        await route.continue();
      });
      for (let press = 0; press < 5; press++) await editor.press("Control+Enter");
      releaseRequests();
      await page.unrouteAll({ behavior: "wait" });
      assert(chatId);
      let queue = await server.api<SessionQueueView>("/session-queue?session_id=" + chatId);
      for (let attempt = 0; attempt < 50 && !queue.queued_messages.some((message) => message.text === busyProbe); attempt++) {
        await Bun.sleep(100);
        queue = await server.api<SessionQueueView>("/session-queue?session_id=" + chatId);
      }
      assert.equal(busyRequests, 1, "busy /messages count");
      assert.equal(queue.queued_messages.filter((message) => message.text === busyProbe).length, 1);
      release();
      console.log(JSON.stringify({ ok: true, service: "composer-submit-once", browser: engine.name() }));
    } finally {
      release();
      await browser.close();
    }
  }
} finally {
  await server.stop();
}
