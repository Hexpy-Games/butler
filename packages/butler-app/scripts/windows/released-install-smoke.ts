import { relaunchInstalledAppForDebugging } from "./installed-app-debug.ts";
/** Proves the published Setup installs and launches the App, the Agent is healthy, one stub chat answers, and silent uninstall removes the App, shortcuts and protocol while keeping user data. */
import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { electronPage, type ElectronPage } from "../../../../tests/support/electron-page-cdp.ts";
import { freeGatewayPort, freePort } from "../../../../tests/support/native-app-server.ts";
import { FIRST_RUN_CONSENT_VERSION } from "../../client/ui/src/app/onboarding.ts";
import { assertShortcuts, bridge, ownedProcesses, ownedSurvivors, powershell, removeProfile, shortcutPaths, waitFor, waitForOwnedExit, type OwnedProcesses } from "./installer-smoke-support.ts";
import { smokeProviderReply, type SmokeProviderCalls } from "./smoke-provider.ts";
import { windowsPowerShellEnvironment } from "../../client/electron/windows-powershell-environment.mjs";

if (process.platform !== "win32" || process.env.GITHUB_ACTIONS !== "true" || process.env.RUNNER_ENVIRONMENT !== "github-hosted") {
  throw new Error("Released installer smoke requires a disposable GitHub-hosted Windows runner");
}
const release = resolve(process.argv[2]);
const version = process.argv[3]?.replace(/^v/u, "");
assert.ok(version && /^\d+\.\d+\.\d+(-preview\.\d+)?$/u.test(version), "A release version is required");
const installer = join(release, `ButlerSetup-${version}-x64.exe`);
const expected = readFileSync(installer + ".sha256", "utf8").trim().split(/\s+/u)[0];
assert.equal(createHash("sha256").update(readFileSync(installer)).digest("hex"), expected);
const root = realpathSync.native(mkdtempSync(join(tmpdir(), "butler-released-e2e-")));
const data = join(root, "data");
const owned: OwnedProcesses = new Map();
const debugPort = await freePort();
// The Agent also binds its content origin on agentPort + 1.
const agentPort = await freeGatewayPort();
let page: ElectronPage | null = null;
const calls: SmokeProviderCalls = { chat: 0, memory: 0, memorySpeakers: new Set<string>() };
let uninstalled = false;
const server = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: async request => {
  assert.equal(new URL(request.url).pathname, "/v1/responses");
  const body = await request.json();
  // Cross-version smoke: the meaning contract is checked on matching source by packaged-app-smoke and the E2E.
  return smokeProviderReply(body, "Reply with Windows release ready.", "Windows release ready.", calls, undefined, false);
} });
const env = { ...windowsPowerShellEnvironment(), HOME: join(root, "home"), USERPROFILE: join(root, "home"), BUTLER_DATA: data,
  LOCALAPPDATA: join(root, "local"), APPDATA: join(root, "roaming"), BUTLER_SECRET_STORE: "file",
  BUTLER_APP_ELECTRON_USER_DATA_DIR: join(root, "profile"),
  BUTLER_APP_SERVER_PORT: String(agentPort), BUTLER_E2E_TIER: "stub", BUTLER_PROVIDER_QUOTA_POLLING: "0",
  OPENAI_API_KEY: "e2e-not-real", OPENAI_BASE_URL: `http://127.0.0.1:${server.port}/v1`,
  BUTLER_APP_ALLOW_PRECONFIRMED_E2E_QUIT: "1",
};
const installed = join(powershell("[Environment]::GetFolderPath('LocalApplicationData')", env), "butler-app");
const updater = join(installed, "Update.exe");
const shortcuts = [join(env.APPDATA, "Microsoft/Windows/Start Menu/Programs/Butler.lnk"), shortcutPaths(env)[1]!];
const started = Date.now();
try {
  assert.ok(!existsSync(installed), "Disposable runner already has a Butler installation");
  assert.equal(powershell("Test-Path 'HKCU:\\Software\\Classes\\butler'", env), "False");
  for (const folder of [env.HOME, data, env.LOCALAPPDATA, env.APPDATA, dirname(shortcuts[1]!)]) mkdirSync(folder, { recursive: true });
  writeFileSync(join(data, "sentinel.txt"), "released data retained\n");
  writeFileSync(join(data, "butler.config.json"), JSON.stringify({ user: { name: "E2E", language: "en" },
    metrics: { enabled: false }, system: { defaultModel: "openai/gpt-6-luna" } }));
  const now = new Date().toISOString();
  mkdirSync(join(data, "personalization"), { recursive: true });
  writeFileSync(join(data, "personalization/onboarding.json"), JSON.stringify({ schema: "butler.first_chat_onboarding.v1",
    status: "complete", gateway: "any", fields: {}, skipped_fields: [], created_at: now, updated_at: now, completed_at: now }));
  run(installer, []);
  await waitFor(() => existsSync(updater), "released one-click install");
  console.log("PHASE setup-done", Date.now() - started);
  await relaunchInstalledAppForDebugging(join(installed, "Butler.exe"), debugPort, env, owned);
  console.log("PHASE relaunched", Date.now() - started);
  page = await electronPage(debugPort);
  console.log("PHASE window", Date.now() - started);
  assert.equal((await bridge(page, "getAppInfo")).version, version);
  assert.equal((await bridge(page, "health")).ok, true);
  console.log("PHASE agent-healthy", Date.now() - started);
  await bridge(page, "updateSettings", { language: "en", onboarding: {
    consent_version: FIRST_RUN_CONSENT_VERSION, accepted_at: now, completed_at: now,
  }, model: "openai/gpt-6-luna", reasoning_effort: "low", access_mode: "ask_first" });
  const session = (await bridge(page, "createSession", { kind: "chat", title: "Published release" })).session;
  await bridge(page, "sendMessage", { chatId: session.id, text: "Reply with Windows release ready.", clientMessageId: crypto.randomUUID() });
  await waitFor(async () => (await bridge(page!, "listTurns", { chatId: session.id })).turns.some((turn: any) => turn.state === "delivered"), "released stub chat");
  console.log("PHASE chat-delivered", Date.now() - started);
  const messages = (await bridge(page, "listMessages", { chatId: session.id })).messages;
  assert.equal(messages.length, 2);
  assert.equal(messages[0].role, "user");
  assert.equal(messages[1].text, "Windows release ready.");
  assert.equal(calls.chat, 1);
  await waitFor(() => shortcuts.every(path => existsSync(path)), "released shortcuts");
  assertShortcuts(shortcuts, true);
  const stub = join(installed, "Butler.exe");
  assert.ok(powershell("(Get-Item 'HKCU:\\Software\\Classes\\butler\\shell\\open\\command').GetValue('')", env).includes(stub));
  ownedProcesses(data, owned);
  await page.expression("setTimeout(() => window.butlerApp.quitApp({confirmed:true}), 50); true");
  page.close(); page = null;
  await waitForOwnedExit(owned, "released App and Agent quit");
  console.log("PHASE quit", Date.now() - started);
  run(updater, ["--uninstall", "--silent"]);
  uninstalled = true;
  await waitFor(() => !existsSync(stub), "released uninstall");
  console.log("PHASE uninstalled", Date.now() - started);
  assertShortcuts(shortcuts, false);
  assert.equal(powershell("Test-Path 'HKCU:\\Software\\Classes\\butler'", env), "False");
  assert.equal(readFileSync(join(data, "sentinel.txt"), "utf8"), "released data retained\n");
  console.log(JSON.stringify({ ok: true, version, sha256: expected, normalInstallLaunch: true,
    chatCalls: calls.chat, shellIntegration: true, uninstallPreservesData: true, leftoverProcesses: 0,
    durationMs: Date.now() - started }));
} finally {
  page?.close();
  ownedProcesses(data, owned);
  for (const { pid } of ownedSurvivors(owned)) { try { process.kill(pid, "SIGKILL"); } catch {} }
  if (!uninstalled && existsSync(updater)) run(updater, ["--uninstall", "--silent"]);
  server.stop(true);
  removeProfile(root, env);
}

function run(command: string, args: string[]) {
  const child = spawnSync(command, args, { env, stdio: "ignore" });
  assert.equal(child.status, 0, `${command}: exit ${child.status}`);
}
