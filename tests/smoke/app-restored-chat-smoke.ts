// test-category: race
import { strict as assert } from "node:assert";
import { mkdtempSync } from "node:fs";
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
try {
  for (const id of ["session_missing_smoke", "optimistic:session:smoke"]) {
    const profile = mkdtempSync(join(tmpdir(), "butler-restored-chat-"));
    let app: Awaited<ReturnType<typeof firstRunElectron>> | undefined;
    try {
      for (let launch = 1; launch <= 3; launch++) {
        app = await firstRunElectron(server, server.url, '[data-test-class="workspace"]', {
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
          let storedId: string | undefined;
          do {
            storedId = await app.page.evaluate(key => JSON.parse(localStorage.getItem(key) ?? "null")?.active_session_id, uiStateKey);
            if (storedId === "draft:chat" || launch === 3) break;
            await new Promise(done => setTimeout(done, 100));
          } while (Date.now() < deadline);
          assert.equal(storedId, "draft:chat", `Draft was not saved for ${id} on launch ${launch}`);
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
  await server.stop();
}
