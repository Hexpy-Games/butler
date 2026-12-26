import { strict as assert } from "node:assert";
import { mkdtempSync } from "node:fs";
import { createServer, request } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { firstRunElectron } from "../support/first-run-electron";
import { createNativeAppServer } from "../support/native-app-server";
import { nativeSmokeRuntime } from "../support/native-smoke-runtime";

const runtime = await nativeSmokeRuntime(import.meta.url);
if (runtime !== null) process.exit(runtime);

const root = process.env.BUTLER_SMOKE_REPOSITORY_ROOT ?? process.cwd();
const electronPackage = resolve(root, "packages/butler-app/client/electron/package.json");
const electron = `process.getBuiltinModule('module').createRequire(${JSON.stringify(electronPackage)})('electron')`;
const uiStateKey = "butler:app-ui-state:v1";
const server = await createNativeAppServer();
let passThrough: ReturnType<typeof createServer> | undefined;
try {
  const { session: { id: chatId } } = await server.api<{ session: { id: string } }>("/sessions", {
    method: "POST", body: JSON.stringify({ kind: "chat", title: "Restored chat" }),
  });
  await server.api("/messages", {
    method: "POST", body: JSON.stringify({ chat_id: chatId, text: "Hello", client_message_id: crypto.randomUUID() }),
  });
  const delivery = Date.now() + 30_000;
  let turnState: string | undefined;
  while (turnState !== "delivered") {
    assert(Date.now() < delivery, `The chat's turn was not delivered within 30 s: ${turnState}`);
    await new Promise(done => setTimeout(done, 100));
    const view = await server.api<{ latest_turn?: { state?: string } }>(`/session-view?session_id=${encodeURIComponent(chatId)}`);
    turnState = view.latest_turn?.state;
  }

  let outage: Promise<void> | undefined;
  let viewsServed = 0;
  let viewsHeld = 0;
  const gateway = new URL(server.url);
  passThrough = createServer(async (incoming, response) => {
    if (incoming.method === "GET" && incoming.url?.startsWith("/session-view?") && outage) {
      viewsHeld++;
      await outage;
      response.writeHead(503, { "content-type": "application/json", "access-control-allow-origin": "app://butler" });
      response.end(JSON.stringify({ error: { code: "storage_busy" } }));
      return;
    }
    const upstream = request({
      hostname: gateway.hostname, port: gateway.port, method: incoming.method, path: incoming.url,
      headers: { ...incoming.headers, host: gateway.host },
    }, (answer) => {
      if (answer.statusCode === 200 && incoming.url?.startsWith(`/session-view?session_id=${encodeURIComponent(chatId)}`)) viewsServed++;
      response.writeHead(answer.statusCode!, answer.headers);
      answer.pipe(response);
    });
    upstream.on("error", () => response.destroy());
    incoming.pipe(upstream);
  });
  await new Promise<void>(done => passThrough!.listen(0, "127.0.0.1", done));
  const address = passThrough.address();
  assert(address && typeof address === "object");
  const appUrl = `http://127.0.0.1:${address.port}/`;

  for (const id of ["session_missing_smoke", "optimistic:session:smoke", chatId]) {
    const expected = id === chatId ? chatId : "draft:chat";
    const profile = mkdtempSync(join(tmpdir(), "butler-restored-chat-"));
    let app: Awaited<ReturnType<typeof firstRunElectron>> | undefined;
    try {
      for (let launch = 1; launch <= 3; launch++) {
        let release: (() => void) | undefined;
        if (id === chatId && launch === 2) { viewsServed = 0; outage = new Promise<void>(done => { release = done; }); }
        app = await firstRunElectron(server, appUrl, '[data-test-class="workspace"]', {
          foreground: false,
          env: { BUTLER_APP_ELECTRON_USER_DATA_DIR: profile },
        });
        if (launch === 1) {
          await app.page.evaluate(({ key, snapshot }) => {
            localStorage.setItem(key, JSON.stringify(snapshot));
          }, { key: uiStateKey, snapshot: { schema: "butler.app-ui-state.v1", active_session_id: id } });
        } else {
          const deadline = Date.now() + 20_000;
          let shown = false;
          while (Date.now() < deadline) {
            shown = await app.main<boolean>(`${electron}.BrowserWindow.getAllWindows().some(w=>w.webContents.getURL().startsWith('app://butler/')&&w.isVisible())`);
            if (shown) break;
            await new Promise(done => setTimeout(done, 100));
          }
          assert(shown, `Window did not show for ${id} on launch ${launch}`);
          if (release) {
            const reply = app.page.locator('[data-test-class~="message"][data-test-class~="assistant"]')
              .filter({ hasText: "Stub reply from the isolated smoke model." });
            while (viewsHeld === 0 && Date.now() < deadline) await new Promise(done => setTimeout(done, 100));
            assert(viewsHeld > 0, "The App did not ask for its last chat");
            assert.equal(await app.page.locator('[data-test-class="new-chat-empty-state"]').count(), 0, "A new chat showed while the chat was still held");
            outage = undefined;
            release();
            const loadBy = Date.now() + 20_000;
            while (viewsServed === 0 && Date.now() < loadBy) await new Promise(done => setTimeout(done, 100));
            assert(viewsServed > 0, "The chat was not loaded again after the failure");
            await reply.waitFor({ timeout: 20_000 });
          }
          let storedId: string | undefined;
          do {
            storedId = await app.page.evaluate(key => JSON.parse(localStorage.getItem(key) ?? "null")?.active_session_id, uiStateKey);
            if (storedId === expected || launch === 3) break;
            await new Promise(done => setTimeout(done, 100));
          } while (Date.now() < deadline);
          assert.equal(storedId, expected, `Last chat was not ${expected} on launch ${launch}`);
        }
        if (launch < 3) {
          const browser = app.context.browser();
          assert(browser);
          let timer: ReturnType<typeof setTimeout> | undefined;
          const disconnected = new Promise<void>((done, fail) => {
            timer = setTimeout(() => fail(new Error("Electron did not disconnect after graceful quit")), 10_000);
            browser.once("disconnected", () => done());
          });
          // The helper's main inspector would hold Node at exit until it detaches.
          await app.main(`process.once("exit", () => process.getBuiltinModule("inspector").close())`);
          try {
            await Promise.all([app.main(`${electron}.app.quit()`), disconnected]);
          } finally {
            clearTimeout(timer);
          }
        }
      }
    } finally {
      await app?.stop();
    }
    console.log(`PASS ${id}`);
  }
} finally {
  passThrough?.closeAllConnections();
  passThrough?.close();
  await server.stop();
}
