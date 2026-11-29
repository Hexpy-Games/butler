import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { chromium, firefox, webkit } from "playwright";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { smokeBrowserArgs } from "../support/smoke-browser.ts";
import { appCopy } from "../../packages/butler-app/client/ui/src/app/copy.ts";
import type { SessionQueueView } from "../../packages/butler-app/client/ui/src/app/types.ts";

let release = () => {};
let started = () => {};
let held = new Promise<void>(r => { release = r; });
let heldStarted = new Promise<void>(r => { started = r; });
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
      const idleProbe = `Idle probe ${engine.name()}`;
      const busyProbe = `Busy probe ${engine.name()}`;
      let idlePosts = 0;
      let busyPosts = 0;
      let sessionPosts = 0;
      page.on("request", (request) => {
        if (request.method() !== "POST") return;
        const path = new URL(request.url()).pathname;
        if (path === "/sessions") sessionPosts += 1;
        if (path === "/messages") {
          const { text } = request.postDataJSON();
          if (text === idleProbe) idlePosts += 1;
          if (text === busyProbe) busyPosts += 1;
        }
      });
      await page.goto(server.url);
      await page.locator('[data-slot="composer-compact-preview"]').click();
      const editor = page.locator('[contenteditable="true"]');
      await editor.fill(idleProbe);
      for (let press = 0; press < 5; press++) await editor.press("Control+Enter");
      await page.getByText("Complete stub answer.", { exact: true }).waitFor();
      assert.equal(idlePosts, 1);
      assert.equal(sessionPosts, 1);
      assert.equal(await page.locator('[data-test-class="user-message-text"]').filter({ hasText: idleProbe }).count(), 1);

      await editor.focus();
      await editor.fill("Hold this turn");
      await editor.press("Control+Enter");
      await heldStarted;
      await page.getByRole("button", { name: appCopy.composer.stop, exact: true }).waitFor();
      await editor.fill(busyProbe);
      const queued = page.waitForResponse((response) => {
        const request = response.request();
        return request.method() === "POST" && new URL(request.url()).pathname === "/messages" &&
          request.postDataJSON().text === busyProbe;
      });
      for (let press = 0; press < 5; press++) await editor.press("Control+Enter");
      const { chat_id: chatId } = (await queued).request().postDataJSON();
      assert.equal(busyPosts, 1);
      const queue = await server.api<SessionQueueView>("/session-queue?session_id=" + chatId);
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
