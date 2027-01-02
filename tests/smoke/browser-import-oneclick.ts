// Real App renderer and native gateway; source data responses are deterministic offline fixtures.
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { createServer } from "node:http";
import { strict as assert } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { getAppCopy } from "../../packages/butler-i18n/src";
import { createNativeAppServer } from "../support/native-app-server";
import { firstRunElectron } from "../support/first-run-electron";
import { nativeSmokeRuntime } from "../support/native-smoke-runtime";
import { settleFirstRun } from "../support/first-run-visual";
import { atScreen, passName, press, skipImport, walkToReady } from "../support/first-run-screens";

const runtime = await nativeSmokeRuntime(import.meta.url);
if (runtime !== null) process.exit(runtime);
const output = process.env.BUTLER_IMPORT_EVIDENCE;
assert.ok(output, "explicit evidence directory required");
const before = process.env.BUTLER_IMPORT_BEFORE_UI;
const stage = process.env.BUTLER_IMPORT_STAGE ?? (before ? "before" : "after");
mkdirSync(join(output, stage), { recursive: true });
const server = await createNativeAppServer({ onboardingComplete: false, uiRoot: resolve(before ?? "packages/butler-app/client/ui/dist") });
let app: Awaited<ReturnType<typeof firstRunElectron>> | undefined;
let mode: "success" | "permission" | "primary" = "success";
let csvReady = false;
let csvDeleted = false;
const runs: { source: string; bookmarks: boolean; passwords: boolean; history: boolean }[] = [];
const captures: string[] = [];
const sources = [{ key: "chrome:work", browser: "chrome", name: "Work", passwords: "direct" },
  { key: "chrome:personal", browser: "chrome", name: "Personal", passwords: "direct" },
  { key: "firefox:default", browser: "firefox", name: "Personal", passwords: "direct" },
  { key: "safari:default", browser: "safari", name: "Safari", passwords: "csv" }];
// Other AI tools: the proxy answers, so the Agent never reads this machine's real tool folders.
const agentSources = [
  { key: "codex", name: "Codex", instructions: true, instructions_file: "~/.codex/AGENTS.md", servers: 3, needs_secret: 1, skipped: 0, unreadable: false },
  { key: "claude-code", name: "Claude Code", instructions: true, instructions_file: "~/.claude/CLAUDE.md", servers: 2, needs_secret: 1, skipped: 0, unreadable: false },
  { key: "opencode", name: "OpenCode", instructions: false, instructions_file: null, servers: 1, needs_secret: 0, skipped: 0, unreadable: false },
  { key: "hermes", name: "Hermes", instructions: true, instructions_file: "~/.hermes/SOUL.md", servers: 0, needs_secret: 0, skipped: 0, unreadable: false }];
const agentSettingsSources = agentSources.map(source => ({
  ...source,
  conversations: source.key === "claude-code",
  items: {
    instructions: source.instructions_file ? [source.instructions_file] : [],
    servers: Array.from({ length: source.servers }, (_, i) => ({ name: `${source.key}-server-${i + 1}`, needs_secret: i < source.needs_secret })),
  },
}));
const agentRuns: string[] = [];
let page: import("playwright").Page;
/** The App's main window; `page` is the window under test. */
let main: typeof page;
const proxy = createServer((request, response) => {
  void handle(request, response).catch(() => { if (!response.headersSent) response.writeHead(500); response.end(); });
});
async function handle(request: import("node:http").IncomingMessage, response: import("node:http").ServerResponse) {
  const url = new URL(request.url!, "http://localhost");
  const { pathname: path } = url;
  const chunks: Buffer[] = []; for await (const chunk of request) chunks.push(Buffer.from(chunk));
  const raw = Buffer.concat(chunks);
  const reply = (data: unknown) => { response.writeHead(200, { "content-type": "application/json" }); response.end(JSON.stringify({ protocol_version: "butler.app.v1", data })); };
  const error = (code: string) => { response.writeHead(422, { "content-type": "application/json" }); response.end(JSON.stringify({ protocol_version: "butler.app.v1", error: { code } })); };
  if (path === "/security/signins") return reply({ available: true, sites: [] });
  if (path === "/security/browser-import/sources") return reply({ sources: fixtureSources });
  if (path === "/security/agent-import/sources") {
    return reply({ sources: url.searchParams.has("include_sessions") ? agentSettingsSources : agentSources });
  }
  if (path === "/security/agent-import/sessions/run") return reply({ state: "idle" });
  if (path === "/mcp-servers") return reply({ servers: [] });
  if (path === "/security/agent-import/start") {
    const input = JSON.parse(raw.toString());
    agentRuns.push(input.source);
    return reply({ run_id: "00000000-0000-4000-8000-000000000002", instructions: Number(input.instructions ?? true), instructions_existing: 0,
      servers: input.servers?.length ?? 3, servers_existing: 0, needs_secret: 1, skipped: 0 });
  }
  if (path === "/security/agent-import/undo") return reply({ instructions: 1, servers: 3 });
  if (path === "/security/browser-import/start") {
    const input = JSON.parse(raw.toString()); runs.push({ source: input.source, bookmarks: input.bookmarks, passwords: input.passwords, history: input.history });
    if (mode === "permission") return error("full_disk_access_required");
    if (mode === "primary" && !input.primary_password) return error("primary_password_required");
    await page.locator('[data-test-class="import-progress"]').waitFor();
    await page.locator('[data-test-class="import-progress"]').scrollIntoViewIfNeeded(); await capture("progress");
    return reply({ run_id: "00000000-0000-4000-8000-000000000001", bookmarks: 120, history: 240, passwords: input.source.startsWith("safari:") ? 0 : 34, invalid: 2, updated: input.source.startsWith("safari:") ? 0 : 5, existing: 0, needs_csv: input.source.startsWith("safari:") });
  }
  if (path === "/security/browser-import/export") return reply({ export_id: "fixture-export" });
  if (path === "/security/browser-import/export/poll") return reply(csvReady ? { run_id: "00000000-0000-4000-8000-000000000001", bookmarks: 0, passwords: 34, updated: 5, invalid: 2, existing: 0, export_id: "fixture-export" } : { waiting: true });
  if (path === "/security/browser-import/export/delete") { csvDeleted = true; return reply({ deleted: true }); }
  if (path === "/security/browser-import/export/cancel") return reply({ cancelled: true });
  if (path === "/security/browser-import/folder") { assert.equal(JSON.parse(raw.toString()).path, resolve("/tmp/browser-import-picked")); mode = "success"; return reply({ selected: true, source: "chrome:work" }); }
  if (path === "/security/browser-import/undo") return reply({ bookmarks: 120, history: 240, passwords: 34 });
  const headers = new Headers();
  for (const [name, value] of Object.entries(request.headers)) if (value && !["host", "connection", "content-length"].includes(name)) headers.set(name, Array.isArray(value) ? value.join(",") : value);
  const upstream = await fetch(new URL(request.url!, server.url), { method: request.method, headers, ...(raw.length ? { body: raw } : {}) });
  response.writeHead(upstream.status, Object.fromEntries([...upstream.headers].filter(([name]) => !["content-encoding", "transfer-encoding", "content-length"].includes(name))));
  if (path === "/events/live") {
    const reader = upstream.body!.getReader(); response.on("close", () => void reader.cancel().catch(() => {}));
    while (!response.destroyed) { const { done, value } = await reader.read(); if (done) break; response.write(value); }
    response.end(); return;
  }
  response.end(Buffer.from(await upstream.arrayBuffer()));
}
let cell = "";
async function capture(state: string) {
  await page.evaluate(async () => { await document.fonts.ready; await new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done()))); });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth + 1), false, state);
  if (smokeCapture) {
    const name = `${cell}-${state}.png`; captures.push(name);
    await page.screenshot({ path: join(output!, stage, name) });
  }
}
type AppCopy = ReturnType<typeof getAppCopy>;
let fixtureSources = sources;
async function wizardCapture(state: string) { await settleFirstRun(page); await capture(state); }
/** Consent is saved and the default model is the registered stub, so setup resumes at profile building. */
async function connectStub() {
  await page.reload();
  await atScreen(page, "learn");
}
/** Part dots, back targets and the import screen (other AI tools) between the AI choice and the questions. */
async function wizardFlow(copy: AppCopy) {
  const text = copy.firstRun;
  const part = (number: number) => page.getByRole("img", { name: text.part(number), exact: true }).count();
  await atScreen(page, "memory");
  await page.locator("[data-memory-choice=\"off\"]").click();
  await page.locator("#first-run-connect-title").waitFor();
  assert.equal(await part(2), 1, "the AI is the second part");
  await wizardCapture("connect");
  await press(page, text.back);
  await atScreen(page, "memory");
  await press(page, text.next);
  await page.locator("#first-run-connect-title").waitFor();
  await connectStub();
  const runsBefore = agentRuns.length;
  await press(page, text.back);
  await atScreen(page, "connect");
  await press(page, text.next);
  await page.locator("[data-agent-import-source]").nth(3).waitFor();
  // Import is one page (other AI tools); browsers are imported from Settings only.
  assert.equal(await part(2), 1, "import belongs to the AI part");
  await wizardCapture("wizard-agents");
  await skipImport(page, text);
  await walkToReady(page, text, { learn: false, setUp: false });
  assert.equal(agentRuns.length, runsBefore, "Skip imports nothing");
  assert.equal(await page.locator("[data-import-source]").count(), 0, "no browser import in first run");
  await wizardCapture("ready");
  for (const step of ["fork", "place", "learn", "import"]) {
    await press(page, text.back);
    await atScreen(page, step);
  }
  await skipImport(page, text);
  await walkToReady(page, text, { learn: false, setUp: false });
  await press(page, text.readyStart);
  await page.locator("[data-test-class=\"first-run-setup\"]").waitFor({ state: "detached" });
}
/** The old UI shows settings as a page; the App has its own window, which `page` then is. */
async function goSettings(section: string) {
  if (before) return void await page.goto(`app://butler/?settings=${section}`);
  await main.evaluate((section) => (window as unknown as { butlerSettingsWindow: { open(request: { section: string }): Promise<unknown> } })
    .butlerSettingsWindow.open({ section }), section);
}
/** Settings → Personalization: one Import button and the import wizard. */
async function agentSettings(copy: AppCopy) {
  await goSettings("personalization");
  const section = page.locator("[data-settings-section-id=\"agent-import\"]");
  const text = copy.settings.agentImport.wizard;
  const openImport = section.getByRole("button", { name: copy.settings.agentImport.run, exact: true });
  await openImport.waitFor();
  assert.equal(await section.getByRole("button").count(), 1);
  assert.equal(await page.locator("[data-settings-section-id=\"import\"]").count(), 0);
  await section.scrollIntoViewIfNeeded(); await capture("agent-import");
  await openImport.click();

  const tools = page.locator("[data-import-wizard-view=\"tools\"]");
  await tools.locator("[data-agent-import-source]").nth(3).waitFor();
  for (const key of ["claude-code", "opencode", "hermes"]) await tools.locator(`[data-agent-import-source="${key}"]`).click();
  await tools.getByRole("button", { name: text.next, exact: true }).click();

  const items = page.locator("[data-import-wizard-view=\"items\"]");
  const instructions = items.locator("[data-agent-import-item=\"instructions\"]");
  await items.getByRole("heading", { name: text.itemsTitle("Codex") }).waitFor();
  await instructions.click();
  await items.getByRole("button", { name: text.back, exact: true }).click();
  await tools.waitFor();
  await tools.getByRole("button", { name: text.next, exact: true }).click();
  await instructions.waitFor();
  assert.equal(await instructions.getAttribute("aria-checked"), "false");

  await items.getByRole("button", { name: text.next, exact: true }).click();
  const review = page.locator("[data-import-wizard-view=\"review\"]");
  await review.getByRole("heading", { name: text.reviewTitle }).waitFor();
  await review.getByRole("button", { name: copy.settings.agentImport.run, exact: true }).click();
  const result = page.locator("[data-import-wizard-view=\"run\"]");
  await result.getByRole("heading", { name: text.doneTitle }).waitFor();
  await result.getByText(copy.settings.agentImport.found(false, 3, false), { exact: true }).waitFor();
  assert.equal(await result.getByText("Codex", { exact: true }).count(), 1);
  await capture("agent-import-result");
  await page.setViewportSize({ width: 390, height: 1000 }); await capture("agent-import-result-390");
  await page.setViewportSize({ width: 1440, height: 1000 });
  assert.equal(agentRuns.at(-1), "codex");
  await result.getByRole("button", { name: copy.settings.agentImport.sessions.done, exact: true }).click();
  await result.waitFor({ state: "hidden" });
}
// Pin the existing renderer override: baseline captures must never swap shared build assets.
process.env.BUTLER_APP_RENDERER_DIST = resolve(before ?? "packages/butler-app/client/ui/dist");
try {
  await new Promise<void>(done => proxy.listen(0, "127.0.0.1", done));
  const address = proxy.address(); assert.ok(address && typeof address !== "string");
  app = await firstRunElectron(server, `http://127.0.0.1:${address.port}`);
  page = main = app.page;
  await app.main(`(()=>{const {dialog}=process.getBuiltinModule('module').createRequire(${JSON.stringify(resolve("packages/butler-app/client/electron/main.mjs"))})("electron");dialog.showOpenDialog=async(_window,options)=>{
    if(options.properties.length!==1 || options.properties[0]!=="openDirectory") throw new Error("folder picker options");
    return {canceled:globalThis.importFolderCanceled===true,filePaths:[${JSON.stringify(resolve("/tmp/browser-import-picked"))}]};
  }})()`);
  await app.main("globalThis.importFolderCanceled=true");
  assert.equal(await page.evaluate(() => (window as unknown as { butlerApp: { pickBrowserFolder: () => Promise<string | null> } }).butlerApp.pickBrowserFolder()), null);
  await app.main("globalThis.importFolderCanceled=false");
  for (const locale of captureCells(["ko", "en"] as const)) for (const theme of captureCells(["light", "dark"] as const)) {
    cell = `${locale}-${theme}-1440`;
    const copy = getAppCopy(locale === "ko" ? "ko-KR" : "en-US");
    await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language: locale, appearance_theme: theme,
      onboarding: { consent_version: null, accepted_at: null, completed_at: null }, wallpaper: { source: { kind: "none" }, motion: "paused", pauseOnBattery: false } }) });
    await page.setViewportSize({ width: 1440, height: 1000 }); await page.reload();
    await page.locator("#first-run-language").selectOption(locale);
    await capture("welcome");
    const name = page.locator("#first-run-name");
    if (await name.count()) await name.fill("Jamie");
    await page.getByRole("button", { name: copy.firstRun.start, exact: true }).click();
    await page.locator("#first-run-consent-title").waitFor();
    await wizardCapture("consent");
    await page.getByRole("button", { name: copy.firstRun.agree, exact: true }).click();
    if (before) {
      await page.locator("[data-first-run-screen=\"import\"]").waitFor();
      await wizardCapture("wizard-import");
      await page.getByRole("button", { name: copy.settings.browserImport.skip, exact: true }).click();
      await page.locator("#first-run-connect-title").waitFor();
      await wizardCapture("connect");
      const current = await server.api<{ onboarding: Record<string, unknown> }>("/settings");
      await server.api("/settings", { method: "PATCH", body: JSON.stringify({ onboarding: { ...current.onboarding, completed_at: new Date().toISOString() } }) });
    } else {
      await passName(page, copy.firstRun, "Jamie");
      await wizardFlow(copy);
    }
    page = main;
    await page.goto("app://butler/");
    if (await page.locator('[data-test-class="mac-window"]').getAttribute("data-left-open") === "false") {
      await page.getByRole("button", { name: copy.titlebar.showLeftPanel, exact: true }).click();
    }
    await page.getByRole("button", { name: copy.library.title, exact: true }).click();
    const emptyBookmarks = page.locator('[data-library-kind="bookmark"]');
    await emptyBookmarks.getByText(copy.library.noItems, { exact: true }).waitFor();
    await capture("drawer-empty");
    if (!before) {
      // Settings opens in its own window.
      const opened = page.context().waitForEvent("page");
      await emptyBookmarks.getByRole("button", { name: copy.settings.pageSections.browserImport, exact: true }).click();
      const settings = await opened;
      await settings.locator('[data-settings-section-id="browser-import"]').waitFor();
      page = settings;
      await agentSettings(copy);
    }
    await goSettings("browser");
    const section = page.locator('[data-settings-section-id="browser-import"]');
    await section.waitFor();
    if (before) await section.locator("[data-import-source]").nth(3).waitFor();
    const history = page.locator('[data-settings-section-id="browser-history"]');
    await history.scrollIntoViewIfNeeded();
    if (!before) assert.equal(await history.getByText(copy.settings.browserImport.history, { exact: true }).count(), 1);
    await capture("history");
    await section.scrollIntoViewIfNeeded();
    if (before) {
      await capture("sources");
      await section.locator("[aria-expanded]").first().click(); // The baseline UI hides item choice in a disclosure.
      await capture("picker");
      await section.locator('[data-import-source="chrome:work"]').click();
      await section.locator('[data-test-class="import-result"]').waitFor();
      await capture("result");
      continue;
    }
    // The section is one button; the dialog walks browser → items → import.
    const bi = copy.settings.browserImport;
    const dialog = page.getByRole("dialog");
    assert.equal(await section.locator("[data-import-source]").count(), 0, "sources live in the dialog");
    await capture("section");
    const openImport = async () => {
      await section.getByRole("button", { name: bi.open, exact: true }).click();
      await dialog.locator('[data-browser-import-step="browser"]').waitFor();
    };
    const choose = async (key: string) => {
      await dialog.locator(`[data-import-source="${key}"]`).click();
      await dialog.getByRole("button", { name: bi.next, exact: true }).click();
      await dialog.locator('[data-browser-import-step="items"]').waitFor();
    };
    const runImport = () => dialog.getByRole("button", { name: bi.run, exact: true }).click();
    const more = async () => {
      await dialog.getByRole("button", { name: bi.more, exact: true }).click();
      await dialog.locator('[data-browser-import-step="browser"]').waitFor();
    };
    await openImport();
    await dialog.locator("[data-import-source]").nth(4).waitFor();
    assert.equal(await dialog.locator("[data-import-source]").count(), 5, "four profiles and file import");
    assert.equal(await dialog.locator('[data-import-source="safari:default"]').getByText("Safari", { exact: true }).count(), 1);
    assert.equal(await dialog.getByRole("radio", { checked: true }).count(), 1, "the first profile is picked");
    await capture("sources");
    await choose("chrome:work");
    assert.equal(await dialog.locator('[aria-current="step"]').innerText(), `2\n${bi.chooseItems}`, "the stepper marks step 2");
    await dialog.locator("legend").filter({ hasText: bi.chooseItems }).waitFor();
    for (const label of [bi.bookmarks, bi.passwords, bi.history]) assert.equal(await dialog.getByRole("checkbox", { name: label, exact: true }).getAttribute("aria-checked"), "true");
    await capture("items");
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
    fixtureSources = [];
    await page.reload();
    await openImport();
    await dialog.getByText(bi.noSources, { exact: true }).waitFor();
    assert.equal(await dialog.getByRole("button", { name: bi.next, exact: true }).isDisabled(), true, "Next waits for a choice");
    await capture("sources-empty");
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
    fixtureSources = sources;
    await page.reload();
    await openImport();
    await choose("chrome:work");
    await runImport();
    await dialog.getByText(bi.result(120, 34, 5, 240, 2), { exact: true }).waitFor();
    await capture("result");
    assert.equal(await dialog.getByRole("button", { name: /되돌리기|Undo/u }).count(), 0, "no undo in Settings");
    assert.equal(await dialog.locator('[data-test-class="import-result"]').getByText("Chrome · Work", { exact: true }).count(), 1, "the result names the profile");
    await more();
    mode = "permission"; await choose("chrome:work"); await runImport();
    await dialog.locator('[data-test-class="import-permission"]').waitFor();
    await capture("permission");
    await dialog.getByRole("button", { name: bi.pickFolder, exact: true }).click();
    await dialog.getByText(bi.result(120, 34, 5, 240, 2), { exact: true }).waitFor();
    await more();
    mode = "primary"; await choose("firefox:default"); await runImport();
    await dialog.getByLabel(bi.primaryPassword, { exact: true }).fill("fixture-primary");
    await capture("primary-password");
    await runImport();
    await dialog.getByText(bi.result(120, 34, 5, 240, 2), { exact: true }).waitFor();
    assert.equal(await dialog.locator('input[type="password"]').count(), 0);
    mode = "success";
    await more();
    csvReady = false; csvDeleted = false;
    await choose("safari:default"); await runImport();
    await dialog.getByText(bi.waitingCsv, { exact: true }).waitFor();
    await capture("csv-waiting");
    csvReady = true;
    await dialog.getByRole("button", { name: bi.deleteCsv, exact: true }).waitFor();
    await dialog.getByText(bi.result(120, 34, 5, 240, 2), { exact: true }).waitFor();
    await capture("csv-result");
    await dialog.getByRole("button", { name: bi.deleteCsv, exact: true }).click();
    await dialog.getByRole("button", { name: bi.deleteCsv, exact: true }).waitFor({ state: "detached" });
    assert.equal(csvDeleted, true, "CSV deletion needs the owner's click");
    await more();
    await choose("chrome:work"); await runImport();
    await dialog.getByText(bi.result(120, 34, 5, 240, 2), { exact: true }).waitFor();
    for (const width of captureCells([320, 390, 430])) { await page.setViewportSize({ width, height: 1000 }); await capture(`result-${width}`); }
    await page.close();
    page = main;
  }
  if (!before) assert.ok(runs.every(run => run.history === true), "history is selected by default");
  assert.equal(server.stubModelCalls.length, 0);
  writeFileSync(join(output, stage, "functional-results.json"), JSON.stringify({ stage, captures, runs, modelCalls: 0 }, null, 2));
  console.log(JSON.stringify({ ok: true, stage, screenshots: captures.length, modelCalls: 0 }));
} catch (error) {
  if (app) {
    await app.page.screenshot({ path: join(output, stage, `${cell}-failure.png`) }).catch(() => {});
    const screen = await app.page.evaluate(() => ({ url: location.href, language: document.documentElement.lang,
      wizard: document.querySelector("[data-first-run-screen]")?.getAttribute("data-first-run-screen"),
      buttons: [...document.querySelectorAll("button")].map(button => button.getAttribute("aria-label") ?? button.textContent) }));
    const settings = await server.api<{ language: string; onboarding: unknown }>("/settings");
    writeFileSync(join(output, stage, "failure.json"), JSON.stringify({ error: String(error), screen, settings: { language: settings.language, onboarding: settings.onboarding } }, null, 2));
  }
  throw error;
} finally {
  await app?.stop(); proxy.closeAllConnections(); proxy.close(); await server.stop();
}
