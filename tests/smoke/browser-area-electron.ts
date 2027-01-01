import { showList } from "../support/electron-list-row";
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { getAppCopy } from "../../packages/butler-i18n/src/index.ts";
import { spawnElectron, stopElectronChild } from "../support/electron-child";
/** Public Browser area on an isolated, real Electron App and stub gateway. */
import { type ChildProcess } from "node:child_process";
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { electronPage, type ElectronPage as Page } from "../support/electron-page-cdp";

import { createNativeAppServer, freePort } from "../support/native-app-server";
import { alignment, publicationStub } from "../support/browser-area-acceptance";
import { appCopy, setAppCopyLanguage } from "../../packages/butler-app/client/ui/src/app/copy";
import { electronMain } from "../support/electron-main-cdp";
import { assertNewTabContent, clickSettled, populatedNewTab } from "../support/browser-newtab-acceptance";
import { smokeElectronArgs } from "../support/smoke-browser";

const root = process.cwd();
const dir = mkdtempSync(join(tmpdir(), "browser-area-"));
const evidence = process.env.BUTLER_BROWSER_EVIDENCE;
if (!evidence) throw new Error("BUTLER_BROWSER_EVIDENCE is required");
mkdirSync(evidence, { recursive: true });
const origin = "app://butler/";
const fixture = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch(request) {
  const path = new URL(request.url).pathname;
  return new Response(`<title>${path === "/second" ? "Second" : "Fixture"}</title><h1>${path}</h1><a href="/second">Next</a><a href="/popup" target="_blank">Popup</a><input aria-label="Field">`, { headers: { "content-type": "text/html" } });
} });
let connected: Page | undefined;
let child: ChildProcess | undefined;
const inspectorPort = await freePort();
const electronModule = `process.getBuiltinModule('module').createRequire(${JSON.stringify(resolve(root, "packages/butler-app/client/electron/package.json"))})('electron')`;
const main = <T>(expression: string) => electronMain<T>(inspectorPort, expression);
const win = `${electronModule}.BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().startsWith(${JSON.stringify(origin)}))`;
const nativeCount = `${win}.contentView.children.filter(v=>'webContents' in v && v.webContents!==${win}.webContents).length`;
let gateway: Awaited<ReturnType<typeof createNativeAppServer>> | undefined;
const logs: string[] = [];
const quits: Array<{ code: number; windows: number; contents: string[] }> = [];

async function stopApp() {
  if (child) await stopElectronChild(child);
}

type QuitEvent = { event: string; at: number; code: number; windows: number; contents: string[] };
/** The App's recorded quit, if it came after `requested`: the previous launch's record also ends in "quit". */
function quitAfter(requested: number): QuitEvent | undefined {
  try {
    const last = (JSON.parse(readFileSync(join(evidence!, "quit-events.json"), "utf8")) as QuitEvent[]).at(-1);
    return last?.event === "quit" && last.at >= requested ? last : undefined;
  } catch { return undefined; } // Not written yet, or read mid-rewrite.
}

function recordRestore(stage: string) {
  const path = join(dir, "profile", "browser", "browser-tabs.json");
  const data = (() => { try { return JSON.parse(readFileSync(path, "utf8")); } catch { return null; } })();
  writeFileSync(join(evidence!, `restore-${quits.length}-${stage}.json`), JSON.stringify({ stage, data }));
}

async function quitAndStop(page: Page) {
  recordRestore("before-quit");
  const requested = Date.now();
  await page.expression("window.butlerApp.quitApp({confirmed:true})");
  // Polled: Bun's fs.watch on Linux can drop the notification of the last quick rewrite (#684).
  let result: QuitEvent | undefined;
  await waitUntil(async () => { result = quitAfter(requested); return result !== undefined; }, "App quit event");
  assert.ok(result);
  assert.equal(result.code, 0);assert.equal(result.windows, 0);assert.deepEqual(result.contents, []);
  recordRestore("after-quit");
  quits.push(result);
  writeFileSync(join(evidence!, "verified-quits.json"), JSON.stringify(quits, null, 2));
  // Bare Electron 44 also remains resident after quit in this runner. Release
  // only our PID after the App has closed and flushed, then test real restore.
  connected?.close();await stopApp();
  recordRestore("after-stop");
}

async function launch({ holdRestore = false } = {}): Promise<Page> {
  const executable = process.env.BUTLER_SMOKE_ELECTRON_EXECUTABLE;
  assert.ok(executable, "BUTLER_SMOKE_ELECTRON_EXECUTABLE must explicitly name Electron 44");
  const debugPort = await freePort();
  mkdirSync(join(dir, "home"), { recursive: true });
  // Gate the renderer's first navigation from a test-owned entry point. The
  // ready event runs before bootstrap's whenReady continuation imports main.
  const entry = join(dir, "bootstrap.mjs");
  writeFileSync(entry, `
    import ${JSON.stringify(resolve(root, "packages/butler-app/client/electron/bootstrap.mjs"))};
    import {APP_RENDERER_ENTRY_URL} from ${JSON.stringify(resolve(root, "packages/butler-app/client/electron/app-renderer-protocol.mjs"))};
    const {app}=process.getBuiltinModule('module').createRequire(${JSON.stringify(resolve(root, "packages/butler-app/client/electron/package.json"))})('electron');
    app.once('ready',()=>{
      const {BrowserWindow}=process.getBuiltinModule('module').createRequire(${JSON.stringify(resolve(root, "packages/butler-app/client/electron/package.json"))})('electron');
      const load=BrowserWindow.prototype.loadURL;
      BrowserWindow.prototype.loadURL=function(url,...args){
        if(url!==APP_RENDERER_ENTRY_URL)return load.call(this,url,...args);
        BrowserWindow.prototype.loadURL=load;
        return new Promise((done,fail)=>{globalThis.releaseRendererLoad=()=>{load.call(this,url,...args).then(done,fail)}});
      };
    });
  `);
  child = spawnElectron(executable, [`--inspect=${inspectorPort}`, `--remote-debugging-port=${debugPort}`,
    ...smokeElectronArgs(), entry], {
    cleanupPaths: [], // The restart flow owns this profile until final teardown.
    onOutput: bytes => logs.push(String(bytes).replace(/(__o\/)[^/\s]+/gu, "$1[redacted]")), env: { ...process.env, HOME: join(dir, "home"), BUTLER_HOME: join(dir, "home"), BUTLER_DATA: gateway!.butlerData,
      BUTLER_APP_ELECTRON_USER_DATA_DIR: join(dir, "profile"), BUTLER_APP_UI_URL: "",
      BUTLER_APP_RENDERER_DIST: resolve(root, "packages/butler-app/client/ui/dist"),
      BUTLER_APP_SERVER_URL: gateway!.url, BUTLER_APP_SERVER_PORT: String(new URL(gateway!.url).port),
      BUTLER_APP_DISABLE_SHELL_REGISTRATION: "1", BUTLER_APP_ALLOW_PRECONFIRMED_E2E_QUIT: "1", BUTLER_E2E_TIER: "stub" } });
  child.on("exit", (code, signal)=>logs.push(JSON.stringify({ event:"child-exit", code, signal })));
  child.on("close", (code, signal)=>logs.push(JSON.stringify({ event:"child-close", code, signal })));
  await waitUntil(() => main<boolean>("Boolean(globalThis.releaseRendererLoad)").catch(() => false), "renderer navigation held");
  assert.match(await main<string>("process.versions.electron"), /^44\./u);
  await main(`(async () => {
    const module=process.getBuiltinModule('module').createRequire(${JSON.stringify(resolve(root, "packages/butler-app/client/electron/package.json"))})(${JSON.stringify(resolve(root, "packages/butler-app/client/electron/browser/tabs.mjs"))});
    const dummy=module.createUserBrowser({getPath:()=>${JSON.stringify(join(dir, "profile"))},on:()=>{}},()=>null);
    const prototype=Object.getPrototypeOf(dummy);const snapshot=prototype.snapshot;
    const open=prototype.open;
    globalThis.holdBrowserRestore=${holdRestore};
    prototype.open=function(){
      if(globalThis.holdBrowserRestore && !this.initialization){
        const read=this.restore.read;
        this.restore.read=async()=>{
          const urls=await read.call(this.restore);
          await new Promise(done=>{globalThis.releaseBrowserRestore=done});
          return urls;
        };
      }
      return open.call(this);
    };
    prototype.snapshot=function(){
      globalThis.browserDebug={areaVisible:this.areaVisible,nativeCovers:this.nativeCovers,tabs:[...this.tabs.values()].map(t=>({id:t.id,status:t.status,covered:t.covered,bounds:t.bounds,attached:Boolean(t.attached),destroyed:t.view?.webContents.isDestroyed()}))};
      return snapshot.call(this);
    };
    globalThis.browserTrace=[];globalThis.quitTrace=[];
    for(const event of ['before-quit','will-quit','quit']) ${electronModule}.app.on(event,(_event,code)=>{globalThis.quitTrace.push({event,code,at:Date.now(),windows:${electronModule}.BrowserWindow.getAllWindows().length,contents:${electronModule}.webContents.getAllWebContents().map(w=>w.getType())});process.getBuiltinModule('node:fs').writeFileSync(${JSON.stringify(join(evidence!, "quit-events.json"))},JSON.stringify(globalThis.quitTrace))});
    const handlers=${electronModule}.ipcMain._invokeHandlers;
    const handler=handlers.get('butler-browser:call');
    handlers.set('butler-browser:call',async (event,op,input) => {
      const entry={op,value:input?.value,owner:input?.owner,at:Date.now()};globalThis.browserTrace.push(entry);
      try{return await handler(event,op,input)}finally{entry.finished=Date.now();entry.children=${win}.contentView.children.length}
    });
    globalThis.releaseRendererLoad();
  })()`);
  const page = await electronPage(debugPort, origin);
  connected = page;
  await main(`(() => {${win}.show();${win}.focus();${win}.webContents.focus()})()`);
  return page;
}

/** Hold the real snapshot read until the mounted renderer has flushed its effects and IPC. */
async function openDuringRestore(page: Page) {
  try {
    // The App reopens the last view, which may be a conversation with its own browser pane; open the hub itself.
    await clickSettled(page, '[data-test-class="browser-entry"]');
    await page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="browser-area"][data-placement="standalone"]')));
    await waitUntil(() => main<boolean>("Boolean(globalThis.releaseBrowserRestore)"), "restore read held");
    await waitUntil(() => main<boolean>("globalThis.browserTrace.some(e=>e.op==='scope' && e.value===false && e.owner==='mine')"), "browser mount effects");
    // The scope and automatic-create effects run in the same passive-effect flush.
    // A renderer task followed by a round-trip drains their already-enqueued IPC.
    const pending = await state(page);
    const creates = await main<number>("globalThis.browserTrace.filter(e=>e.op==='create').length");
    assert.equal(creates, 0, "renderer must not create a tab while restore is pending");
    assert.deepEqual(pending.tabs, [], "pending restore has no speculative tabs");
  } finally {
    await main("globalThis.holdBrowserRestore=false;globalThis.releaseBrowserRestore?.();globalThis.releaseBrowserRestore=null");
  }
  await waitUntil(() => main<boolean>("globalThis.browserTrace.some(e=>e.op==='open' && e.finished)"), "restore completed");
}

async function waitUntil(read: () => Promise<boolean>, label: string) {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    if (await read()) return;
    await new Promise(done => setTimeout(done, 100));
  }
  throw new Error(`Timed out: ${label}`);
}
async function click(page: Page, name: string) {
  const selector = `Array.from(document.querySelectorAll('button,[role="button"]')).find(e =>
    (e.getAttribute('aria-label') || e.textContent).trim() === ${JSON.stringify(name)})`;
  await main(`${win}.webContents.focus()`);
  await waitUntil(() => page.expression(`(() => {
    const node=${selector};
    if (!node || node.disabled || node.getAttribute('aria-disabled')==='true') return false;
    const rect=node.getBoundingClientRect();
    if (rect.width<=0 || rect.y<0 || rect.bottom>innerHeight) return false;
    for(let parent=node;parent;parent=parent.parentElement) {
      if(parent.getAnimations().some(animation=>animation.playState==='running' && animation.timeline instanceof DocumentTimeline && animation.effect?.getComputedTiming().iterations!==Infinity)) return false;
    }
    return true;
  })()`), `button ${name} ready`);
  await page.clickText(name, 'button,[role="button"]');
  if (name === "Browser" || name === "브라우저") await page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="browser-area"]')));
}
async function escape(page: Page) {
  await main(`${win}.webContents.focus()`);
  await page.expression("document.querySelector('[role=combobox]')?.focus()");
  await page.press("Escape");
}
async function navigate(page: Page, url: string) {
  if (!await page.expression("Boolean(document.querySelector('input[aria-label=\"Address\"]'))")) {
    await page.clickSelector('[data-slot="address-field"] [role="button"]');
  }
  await page.waitForFunction(() => Boolean(document.querySelector('input[aria-label="Address"]')));
  await page.expression(`(() => {
    const input = document.querySelector('input[aria-label="Address"]');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(input,${JSON.stringify(url)});
    input.dispatchEvent(new Event('input',{bubbles:true}));
  })()`);
  await page.expression("document.querySelector('input[aria-label=\"Address\"]').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}))");
}

async function state(page: Page) {
  return await page.expression('window.butlerBrowser.call("state")') as { activeId: string; tabs: Array<{ id: string; owner: string; title: string; url: string; status: string; canBack: boolean }> };
}
async function call(page: Page, op: string, input = {}) {
  return await page.expression(`window.butlerBrowser.call(${JSON.stringify(op)}, ${JSON.stringify(input)})`);
}
async function waitTitle(page: Page, title: string) {
  await waitUntil(async () => (await state(page)).tabs.some(tab => tab.title === title && tab.status === "idle"), `title ${title}`);
}
async function waitTitlebar(page: Page, title: string) {
  await waitUntil(async () => await page.expression(`document.querySelector('[data-test-class="titlebar-title"]')?.textContent ?? ""`) === title, `titlebar ${title}`);
}
async function shot(_page: Page, name: string) {
  if (!smokeCapture) return;
  await _page.evaluate(() => new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))));
  const executable = process.env.BUTLER_WINDOW_CAPTURE_EXECUTABLE;
  assert.ok(executable, "BUTLER_WINDOW_CAPTURE_EXECUTABLE must name the platform window-capture example");
  const source = await main<string>(`${win}.getMediaSourceId()`);
  const id = source.split(":")[1];assert.ok(id && /^\d+$/u.test(id));
  const result = Bun.spawnSync([executable, id, join(evidence!, `${name}.png`)]);
  assert.equal(result.exitCode, 0, result.stderr.toString());
}

async function artifact(page: Page) {
  await gateway!.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "ko", appearance_theme: "light", access_mode: "full_access" }) });
  setAppCopyLanguage("ko");
  await gateway!.api("/messages", { method: "POST", body: JSON.stringify({ chat_id: "general", text: "Publish browser output", client_message_id: crypto.randomUUID() }) });
  let outputId = "";
  await waitUntil(async () => {
    const result = await gateway!.api<{ artifacts: Array<{ id: string; kind: string }> }>("/artifacts?session_id=general");
    outputId = result.artifacts.find(item=>item.kind === "web")?.id ?? "";
    return Boolean(outputId);
  }, "real stub publication");
  const view = await gateway!.api<{ url: string }>(`/outputs/${outputId}/view`);
  await waitUntil(async () => {
    const publication = await gateway!.api<{ latest_turn?: { state: string }; messages: Array<{ artifacts?: Array<{ id: string }> }> }>("/session-view?session_id=general");
    return publication.latest_turn?.state === "delivered" && publication.messages.some(message=>message.artifacts?.some(item=>item.id===outputId));
  }, "delivered output message");
  await page.reload();
  await waitUntil(() => page.expression(`Array.from(document.querySelectorAll('[data-test-class="rail-butler"]')).some(e=>e.getAttribute("aria-label")===${JSON.stringify(appCopy.lists.butler)})`), "general navigation loaded");
  await page.clickText(appCopy.lists.butler, '[data-test-class="rail-butler"]');
  await page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="message-artifact-list"] [aria-label="Output"]')));
  await page.clickText("Output", '[data-test-class="message-artifact-list"] *');
  await page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="artifact-viewer"] iframe')));
  await click(page, "브라우저에서 열기");
  await waitTitle(page, "Published Browser Output");
  const snapshot = await state(page);
  const output = snapshot.tabs.find(tab=>tab.id === snapshot.activeId);
  assert.ok(output && (output as { owner?: string }).owner === "conversation:general", "artifact uses conversation tab");
  const publicationAddress = (url: URL) => {
    const [, route, capability, ...entry] = url.pathname.split("/");
    assert.equal(route, "__o");
    const [id, revision] = Buffer.from(capability?.split(".")[0] ?? "", "base64url").toString().split(":");
    return { origin:url.origin, id, revision, entry:entry.join("/") };
  };
  assert.deepEqual(publicationAddress(new URL(output.url)), publicationAddress(new URL(view.url)), "fresh capability addresses the published output revision");
  await shot(page, "ko-light-output-open");
  await call(page, "close", { id: output.id });
  await gateway!.api("/settings", { method:"PATCH", body:JSON.stringify({ language:"en", appearance_theme:"dark" }) });
  await page.reload(); await click(page, "Browser");
}

async function screenStates(page: Page, locale: string, theme: string) {
  await gateway!.api("/settings", { method: "PATCH", body: JSON.stringify({ language: locale, appearance_theme: theme }) });
  await page.reload();
  await click(page, locale === "ko" ? "브라우저" : "Browser");
  await shot(page, `${locale}-${theme}-idle`);
  await showList(page); // Search is a tool of the lists.
  await click(page, locale === "ko" ? "검색" : "Search");
  await page.waitForFunction(() => Boolean(document.querySelector('[data-slot="native-view-slot"][data-occluded] img')));
  await page.waitForFunction(() => {
    const overlays = [...document.querySelectorAll('[data-slot="dialog-overlay"],[data-slot="dialog-content"]')];
    return overlays.length === 2 && overlays.every(node=>!node.getAnimations({ subtree:true }).some(animation=>animation.playState === "running"));
  });
  await waitUntil(() => main<boolean>(`${nativeCount} === 0`), "covered page detached");
  assert.ok(await main<boolean>(`${nativeCount} === 0`), "covered page detached");
  await shot(page, `${locale}-${theme}-overlay-still`);
  await escape(page);
  await page.waitForFunction(() => document.querySelector('[data-slot="dialog-overlay"]') === null);
  await page.clickSelector('[data-test-class="chrome-floating-toggle-layer"] button');
  await waitUntil(() => main<boolean>(`${nativeCount} === 1`), "overlay native view restored");
}
try {
  gateway = await createNativeAppServer({ uiRoot: resolve(root, "packages/butler-app/client/ui/dist"),
    stubReply: request => request.stream ? "Published." : "{}", stubToolCall: publicationStub() });
  await gateway.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "en" }) });
  let page = await launch();
  await main(`${win}.setSize(1440, 900)`);
  await page.waitForFunction(() => innerWidth === 1440);
  await page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="browser-entry"]')));
  await quitAndStop(page);
  page=await launch();await main(`${win}.setSize(1440,900)`);
  await page.waitForFunction(()=>Boolean(document.querySelector('[data-test-class="browser-entry"]')));
  await shot(page, "before-en-light-workspace");
  await waitUntil(() => main<boolean>(`${electronModule}.webContents.getAllWebContents().length === 1`), "startup auxiliary contents closed");
  assert.equal(await main<number>(`${electronModule}.webContents.getAllWebContents().length`), 1, "no web tab process before Browser activation");
  await page.clickText(getAppCopy("en-US").lists.butler, '[data-test-class="rail-butler"]');
  await click(page, "Browser");
  await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Address");
  assert.equal((await state(page)).tabs.length, 1, "hub creates exactly one new tab");
  await assertNewTabContent(page, "en");
  await waitTitlebar(page, "New tab");
  for (const locale of captureCells(["ko", "en"])) for (const theme of captureCells(["dark", "light"])) {
    await gateway.api("/settings", { method:"PATCH", body:JSON.stringify({ language:locale, appearance_theme:theme }) });
    await page.reload(); await click(page, locale === "ko" ? "브라우저" : "Browser");
    await assertNewTabContent(page, locale);
    await waitUntil(() => main<boolean>(`${nativeCount} === 0`), "new-tab native view detached");
    assert.equal(await main<number>(nativeCount), 0, "new tab has no attached native document");
    await shot(page, `${locale}-${theme}-empty`);
  }
  await gateway.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "en", appearance_theme: "light" }) });
  await populatedNewTab(page, gateway, [
    { url: new URL("/first", fixture.url).href, title: "Fixture" },
    { url: new URL("/second", fixture.url).href, title: "Second" },
  ], () => shot(page, "en-light-newtab-populated"));
  await navigate(page, `http://127.0.0.1:${fixture.port}/first`);
  await waitTitle(page, "Fixture");
  await waitTitlebar(page, "Fixture");
  let snapshot = await state(page); const first = snapshot.activeId;
  await navigate(page, `http://127.0.0.1:${fixture.port}/second`);
  await waitTitle(page, "Second");
  await waitTitlebar(page, "Second");
  await click(page, "Back"); await waitTitle(page, "Fixture");
  await click(page, "Forward"); await waitTitle(page, "Second");
  await click(page, "Reload"); await waitTitle(page, "Second");
  await page.clickText(getAppCopy("en-US").lists.butler, '[data-test-class="rail-butler"]');
  await click(page, "Browser");
  await waitTitle(page, "Second");
  await alignment(page, main, win, evidence);
  await call(page, "create", { url: `http://127.0.0.1:${fixture.port}/another` });
  await waitUntil(async () => (await state(page)).tabs.some(t => t.url === `http://127.0.0.1:${fixture.port}/another` && t.title === "Fixture" && t.status === "idle"), "second local page");
  snapshot = await state(page);
  await call(page, "activate", { id: snapshot.tabs.find(t => t.url.endsWith("/another"))!.id }); await waitTitlebar(page, "Fixture");
  await call(page, "move", { tabId: first, toGroupId: "mine", index: 1 });
  assert.equal((await state(page)).tabs[1]!.id, first);
  await call(page, "activate", { id: first });
  await waitTitlebar(page, "Second");
  for (const locale of captureCells(["ko", "en"])) for (const theme of captureCells(["light", "dark"])) await screenStates(page, locale, theme);
  await artifact(page);
  await call(page, "activate", { id:first });
  await waitUntil(() => main<boolean>(`${nativeCount} === 1`), "native page after artifact return");
  await shot(page, "after-artifact-return");
  // Restart restores the owner's own tabs; conversation tabs (here the pane's empty new tab) belong to their chat.
  const restoredUrls = (await state(page)).tabs.filter(tab=>tab.owner==="mine").map(tab=>tab.url);
  await quitAndStop(page);
  page = await launch({ holdRestore: true });
  await main(`${win}.setSize(1440,900)`);
  await page.waitForFunction(() => Boolean(document.querySelector('[data-test-class="browser-entry"]')));
  await openDuringRestore(page);
  await waitUntil(async () => (await state(page)).tabs.length === restoredUrls.length, "restore tab count");
  assert.deepEqual((await state(page)).tabs.map(tab=>tab.url), restoredUrls, "restart restores complete ordered URLs");
  const restoredFirst = (await state(page)).tabs.find(tab=>tab.url.endsWith("/second"))!.id;
  await call(page, "close", { id: restoredFirst }); assert.equal((await state(page)).tabs.length, 1);
  await shot(page, "restart-restored");
  for (const locale of ["ko", "en"]) for (const theme of ["light", "dark"]) {
    await gateway.api("/settings", { method:"PATCH", body:JSON.stringify({ language:locale, appearance_theme:theme }) });
    await page.reload(); await click(page, locale === "ko" ? "브라우저" : "Browser");
    await main(`(() => {for(let i=0;i<5;i++)${electronModule}.app.emit('child-process-gone',{}, {type:'GPU',reason:'crashed'})})()`);
    await waitUntil(async () => (await page.expression<{ enabled: boolean; blocked: boolean }>('window.butlerBrowser.call("state")')).blocked, "GPU loss breaker");
    assert.equal(await page.expression("document.querySelector('[data-test-class=\"browser-entry\"]').getAttribute(\"aria-disabled\")"), "true");
    await shot(page, `${locale}-${theme}-disabled`);
    if (!(locale === "en" && theme === "dark")) {
      await quitAndStop(page);page=await launch(); await main(`${win}.setSize(1440,900)`);
      await page.waitForFunction(()=>Boolean(document.querySelector('[data-test-class="browser-entry"]')));
    }
  }
  writeFileSync(join(evidence, "electron-result.json"), JSON.stringify({ ok: true, quits, logs, tabs: (await state(page)).tabs.length }));
} catch (error) {
  writeFileSync(join(evidence, "electron-failure.txt"), `${String(error)}\n${logs.join("\n")}`);
  if (gateway) {
    const publication = await gateway.api<{ latest_turn?: { state: string } }>("/session-view?session_id=general").then(view=>({ state:view.latest_turn?.state })).catch(error=>({ error:String(error) }));
    writeFileSync(join(evidence, "publication-failure.json"), JSON.stringify(publication));
  }
  writeFileSync(join(evidence, "browser-private-debug.json"), JSON.stringify(await main("globalThis.browserDebug").catch(()=>null) ?? null));
  writeFileSync(join(evidence, "quit-trace.json"), JSON.stringify(await main("globalThis.quitTrace").catch(()=>null) ?? null));
  if (connected) {
    writeFileSync(join(evidence, "failure-ipc.json"), JSON.stringify(await main("globalThis.browserTrace").catch(()=>null) ?? null));
    writeFileSync(join(evidence, "failure-dom.json"), JSON.stringify(await connected.expression("({text:document.body.innerText,focus:document.activeElement?.outerHTML,overlays:Array.from(document.querySelectorAll('[data-slot=dialog-overlay],[data-slot=dialog-content],[data-slot=native-view-slot]')).map(e=>({html:e.outerHTML.slice(0,1000),rect:e.getBoundingClientRect().toJSON()}))})").catch(()=>null)));
    await shot(connected, "electron-failure-screen").catch(()=>{});
  }
  writeFileSync(join(evidence, "electron-failure.txt"), `${String(error)}\n${logs.join("\n")}`);
  throw error;
} finally {
  connected?.close(); await stopApp(); fixture.stop(true); await gateway?.stop(); rmSync(dir, { recursive: true, force: true });
}
