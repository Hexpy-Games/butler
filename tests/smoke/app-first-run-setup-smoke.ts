import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { chooseReplyLanguage, verifyReplyLanguageSaved, walkToReady } from "../support/first-run-reply-language";
import { connectToElectronPage, connectToSettingsWindow, waitForExpression, evaluateBoolean, evaluateString, clickButton, fillInput, waitForHeading, waitForText, type CdpClient } from "../support/first-run-cdp";
import { spawnElectron, stopElectronChild } from "../support/electron-child";
import { smokeElectronArgs } from "../support/smoke-browser.ts";
import { freeGatewayPort } from "../support/native-app-server.ts";
import { spawnSync, type ChildProcess } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer as createHttpServer, type Server as HttpServer } from "node:http";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { prepareBundledAgentResource } from "../../packages/butler-app/scripts/release/package-app-release.ts";

const root = process.cwd();
const electronBin = resolve(
  root,
  "packages",
  "butler-app",
  "client",
  "electron",
  "node_modules",
  ".bin",
  process.platform === "win32" ? "electron.cmd" : "electron",
);
const electronAppRoot = resolve(
  root,
  "packages",
  "butler-app",
  "client",
  "electron",
);
const uiRoot = resolve(root, "packages", "butler-app", "client", "ui", "dist");
const tempDir = mkdtempSync(join(tmpdir(), "butler-app-first-run-smoke-"));
const dataDir = join(tempDir, "data");
const electronProfileDir = join(tempDir, "electron-profile");
const smokeHome = join(tempDir, "home");
mkdirSync(join(smokeHome, ".codex"), { recursive: true });
const firstRunSelector = "[data-test-class=\"first-run-setup\"]";
const forbiddenCopy = [
  "gateway",
  "Gateway",
  "persona",
  "Persona",
  "nickname",
  "Nickname",
  "이름",
  "닉네임",
  "페르소나",
  "관심사",
  "직업",
  "프로필",
];

const stubModelId = "smoke-local-model";
let stubModelServer: HttpServer | null = null;
let stubModelPort = 0;

let electronProcess: ChildProcess | null = null;
let appServerPort: number | null = null;
let cdp: CdpClient | null = null, electronDebugPort = 0;
let ownedListenerPids = new Set<number>();
const output: string[] = [];

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function freePort(): Promise<number> {
  return await new Promise((resolvePort, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      if (!address || typeof address === "string") {
        server.close(() => reject(new Error("Could not allocate a local port.")));
        return;
      }
      server.close(() => resolvePort(address.port));
    });
  });
}

function listenerPids(port: number): number[] {
  if (process.platform === "win32") return [];
  const result = spawnSync("lsof", [`-tiTCP:${port}`, "-sTCP:LISTEN"], {
    encoding: "utf8",
  });
  return result.stdout
    .split(/\s+/u)
    .filter(Boolean)
    .map((value) => Number(value))
    .filter((value) => Number.isInteger(value) && value > 0);
}

function assertPortAvailable(port: number): void {
  const pids = listenerPids(port);
  if (pids.length > 0) {
    throw new Error(
      `Refusing to use port ${port}; already listening pid(s): ${pids.join(", ")}.`,
    );
  }
}

async function waitForPortClear(port: number, timeoutMs = 2500): Promise<void> {
  const startedAt = Date.now();
  while (Date.now() - startedAt < timeoutMs) {
    if (listenerPids(port).length === 0) return;
    await new Promise((resolveWait) => setTimeout(resolveWait, 100));
  }
  const pids = listenerPids(port);
  if (pids.length > 0) {
    throw new Error(
      `Test app-server port ${port} is still listening after cleanup: ${pids.join(", ")}.`,
    );
  }
}

async function cleanupOwnedPort(
  port: number,
  ownedPids: Set<number>,
): Promise<void> {
  if (process.platform === "win32" || ownedPids.size === 0) return;
  const pids = listenerPids(port).filter((pid) => ownedPids.has(pid));
  for (const pid of pids) {
    try {
      process.kill(pid, "SIGTERM");
    } catch {
      // Best-effort cleanup for a smoke-test-owned managed server.
    }
  }
  await waitForPortClear(port);
}

async function expectNoForbiddenCopy(
  client: CdpClient,
  allowed = new Set<string>(),
): Promise<void> {
  const text = await evaluateString(
    client,
    "document.body?.innerText?.trim() ?? ''",
  );
  for (const forbidden of forbiddenCopy) {
    if (allowed.has(forbidden)) continue;
    assert(!text.includes(forbidden), `unexpected first-run copy: ${forbidden}`);
  }
}

function stageNativeAgentInstallation(workDir: string): string {
  const prebuilt = process.env.BUTLER_FIRST_RUN_NATIVE_AGENT_EXECUTABLE?.trim();
  if (!prebuilt) {
    return join(prepareBundledAgentResource(root, workDir).resourceDir, "bin", "butler-agent");
  }
  assert(isAbsolute(prebuilt) && existsSync(prebuilt), `BUTLER_FIRST_RUN_NATIVE_AGENT_EXECUTABLE is not an absolute existing path: ${prebuilt}`);
  const installation = join(workDir, "bundled-agent");
  const resources = join(installation, "resources");
  mkdirSync(join(installation, "bin"), { recursive: true });
  cpSync(prebuilt, join(installation, "bin", "butler-agent"), { mode: 2 /* COPYFILE_FICLONE */ });
  cpSync(resolve(root, "packages", "butler-agent", "resources"), resources, { recursive: true });
  cpSync(uiRoot, join(resources, "app-client", "dist"), { recursive: true });
  // Same manifest prepare-native-agent.mjs writes; Electron checks its version.
  const cargo = readFileSync(resolve(root, "packages", "butler-agent", "rust", "crates", "butler-agent-cli", "Cargo.toml"), "utf8");
  const version = cargo.match(/^version\s*=\s*"([^"]+)"/mu)?.[1];
  const appVersion = JSON.parse(readFileSync(join(electronAppRoot, "package.json"), "utf8")).version;
  assert(version && appVersion, "native Agent or App version is missing");
  writeFileSync(join(installation, "native-agent-manifest.json"), `${JSON.stringify({
    schema: "butler.native-agent-payload.v1", version, appVersion, platform: process.platform,
    architecture: process.arch, binary: "bin/butler-agent", resources: "resources",
  }, null, 2)}\n`);
  return join(installation, "bin", "butler-agent");
}

/** An OpenAI-compatible model list, for the first run's "Other" server path. */
async function startStubModelServer(): Promise<void> {
  stubModelServer = createHttpServer((request, response) => {
    if (request.method === "GET" && /\/models$/u.test(request.url ?? "")) {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ object: "list", data: [{ id: stubModelId, object: "model" }] }));
      return;
    }
    response.writeHead(404, { "content-type": "application/json" });
    response.end("{}");
  });
  await new Promise<void>((done) => stubModelServer!.listen(0, "127.0.0.1", done));
  const address = stubModelServer.address();
  stubModelPort = typeof address === "object" && address ? address.port : 0;
}

async function main(): Promise<void> {
  assert(
    existsSync(electronBin),
    "Electron binary is missing; run npm --prefix packages/butler-app/client/electron install first.",
  );
  assert(
    existsSync(join(uiRoot, "index.html")),
    "UI dist is missing; run npm --prefix packages/butler-app/client/ui run build first.",
  );

  await startStubModelServer();
  const serverPort = await freeGatewayPort();
  appServerPort = serverPort;
  const debugPort = electronDebugPort = await freePort();
  assertPortAvailable(serverPort);
  assertPortAvailable(debugPort);
  // Unpackaged Electron resolves the native Agent from an absolute
  // BUTLER_NATIVE_AGENT_EXECUTABLE whose installation root (bin/..) carries
  // resources/ (bundled-native-agent.mjs). By default the smoke stages that
  // installation with the release producer (prepare-native-agent.mjs, static
  // ONNX Runtime; its cache lives under the Rust target dir). Set
  // BUTLER_FIRST_RUN_NATIVE_AGENT_EXECUTABLE to a prebuilt/locally built
  // butler-agent to skip the producer; it is staged with the repository
  // resources and the built UI the same way.
  const nativeAgentExecutable = stageNativeAgentInstallation(
    join(tempDir, "bundled-agent-resource"),
  );
  const nodePath = spawnSync("which", ["node"], { encoding: "utf8" }).stdout.trim();
  const smokePath = nodePath
    ? `${dirname(nodePath)}:/usr/bin:/bin:/usr/sbin:/sbin`
    : (process.env.PATH ?? "/usr/bin:/bin:/usr/sbin:/sbin");
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    BUTLER_BUN: process.execPath,
    BUTLER_DATA: dataDir,
    BUTLER_HOME: root,
    HOME: smokeHome,
    CODEX_HOME: join(smokeHome, ".codex"),
    BUTLER_APP_GATEWAY_PID_FILE: "off",
    BUTLER_NATIVE_AGENT_EXECUTABLE: nativeAgentExecutable,
    // File secret store: Butler Vault is password-only and never touches this machine's keychain.
    BUTLER_SECRET_STORE: "file",
    BUTLER_APP_SERVER_PORT: String(serverPort),
    LANG: "ko_KR.UTF-8",
    LC_ALL: "ko_KR.UTF-8",
    PATH: smokePath,
  };
  delete env.BUTLER_APP_SERVER_URL;
  delete env.BUTLER_APP_UI_URL;
  delete env.BUTLER_APP_DEV_ORIGIN;
  delete env.BUTLER_APP_SERVER_BRIDGE;
  delete env.BUTLER_APP_SERVER_DB;
  delete env.BUTLER_APP_BUTLER_HOME;
  delete env.BUTLER_APP_BUNDLED_AGENT_DIR;

  electronProcess = spawnElectron(
    electronBin,
    [
      `--remote-debugging-port=${debugPort}`, ...smokeElectronArgs(),
      `--user-data-dir=${electronProfileDir}`,
      "--lang=ko-KR",
      electronAppRoot,
    ],
    {
      cleanupPaths: [electronProfileDir],
      cwd: root,
      env,
      onOutput: bytes => output.push(String(bytes)),
    },
  );

  await verifyAppStartup(debugPort, serverPort);
  reportFirstRun(serverPort);
}

async function verifyAppStartup(debugPort: number, serverPort: number): Promise<void> {
  cdp = await connectToElectronPage(debugPort, `http://127.0.0.1:${serverPort}/`, electronProcess);
  ownedListenerPids = new Set(listenerPids(serverPort));
  await waitForExpression(
    cdp,
    "typeof window.butlerApp === 'object' && window.butlerApp?.protocolVersion === 'butler.app.v1'",
    "sandbox preload app bridge",
  );
  await waitForExpression(
    cdp,
    `document.querySelector(${JSON.stringify(firstRunSelector)}) !== null`,
    "first-run setup root",
  );
  const setupDragRegion = await evaluateString(
    cdp,
    "getComputedStyle(document.querySelector('[data-test-class=\"setup-wizard-drag-lane\"]')).getPropertyValue(\"-webkit-app-region\")",
  );
  assert(
    setupDragRegion === "drag",
    `first-run drag lane should be draggable, got ${setupDragRegion}`,
  );

  await verifyFirstRun(cdp);
}

function reportFirstRun(serverPort: number): void {
  console.log(JSON.stringify({
    ok: true,
    service: "butler-app-first-run-setup-smoke",
    checks: [
      "sandbox-preload-app-bridge",
      "electron-first-run-visible",
      "first-run-drag-lane",
      "system-language-ko-preselected",
      "first-run-honors-dark-theme",
      "welcome-then-pick-an-ai",
      "no-language-safety-install-screens",
      "no-normal-gateway-selector",
      "no-internal-names-copy",
      "top-provider-cards",
      "no-jargon-in-ai-list",
      "openai-compatible-server-models",
      "workspace-gate-opens-after-connection",
      "lands-in-butler-conversation",
      "reply-ui-language-preselection-resume-nondefault-choice",
      "reply-explicit-persistence-ui-language-independence-ask-once",
      "reply-six-responsive-widths",
    ],
    appServerUrl: `http://127.0.0.1:${serverPort}/`,
  }));
}

const welcomeTitle = "반갑습니다", consentTitle = "시작하기 전에 확인해 주세요", nameTitle = "안녕하세요, 어떻게 불러드리면 될까요?";
async function verifyFirstRun(cdp: CdpClient): Promise<void> {
  // Welcome: the system's language, no safety or install screen; the agent prepares in the background.
  await waitForHeading(cdp, welcomeTitle);
  await expectNoForbiddenCopy(cdp);
  assert(await evaluateBoolean(cdp, "Boolean(document.querySelector('[data-setup-mark]')) && !document.querySelector('[data-first-run-screen] [data-test-class=\"butler-thinking-mark\"]')"), "intro uses the plain still mark");
  const selectedLanguage = await evaluateString(
    cdp,
    "document.querySelector('#first-run-language')?.value ?? ''",
  );
  assert(selectedLanguage === "ko", "system language did not preselect Korean");
  for (const retired of ["언어 선택", "안전고지", "버틀러 Agent를 준비합니다", "모델 설정"]) {
    assert(!(await evaluateBoolean(cdp, `document.body.innerText.includes(${JSON.stringify(retired)})`)), `retired first-run screen visible: ${retired}`);
  }

  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-color-scheme", value: "dark" }],
  });
  await waitForExpression(
    cdp,
    "document.body.classList.contains('theme-dark')",
    "first-run dark theme class",
  );
  const firstRunDarkText = await evaluateString(
    cdp,
    `getComputedStyle(document.querySelector(${JSON.stringify(firstRunSelector)})).color`,
  );
  const darkTextChannels = firstRunDarkText.match(/\d+(?:\.\d+)?/gu)?.slice(0, 3).map(Number) ?? [];
  assert(
    darkTextChannels.length === 3 && darkTextChannels.every((channel) => channel > 180),
    `first-run text should use dark-theme foreground, got ${firstRunDarkText}`,
  );
  await cdp.send("Emulation.setEmulatedMedia", { features: [] });

  await clickButton(cdp, "시작하기");
  await waitForHeading(cdp, consentTitle);
  await clickButton(cdp, "동의하지 않음");
  await waitForHeading(cdp, welcomeTitle);
  assert(await evaluateBoolean(cdp, "document.activeElement?.id === 'first-run-start'"), "Decline focuses Start");
  await clickButton(cdp, "시작하기");
  await clickButton(cdp, "동의하고 계속");
  await waitForHeading(cdp, nameTitle);
  await expectNoForbiddenCopy(cdp, new Set(["이름"]));
  await fillInput(cdp, "#first-run-name", "지수");
  await clickButton(cdp, "다음");
  await verifyMemoryStep(cdp);
  await waitForHeading(cdp, "어떤 AI와 일할까요?");
  await expectNoForbiddenCopy(cdp);
  const topCards = await evaluateString(
    cdp,
    "Array.from(document.querySelectorAll('[data-test-class=\"first-run-top-cards\"] [data-card-id]')).map((card) => card.getAttribute('data-card-id')).join(',')",
  );
  assert(topCards.startsWith("chatgpt,chatgptCodex,claude,gemini"), `top provider cards: ${topCards}`);
  for (const jargon of ["OAuth", "credential", "provider", "endpoint"]) {
    assert(!(await evaluateBoolean(cdp, `document.body.innerText.includes(${JSON.stringify(jargon)})`)), `jargon in the AI list: ${jargon}`);
  }

  await verifyConnection(cdp);
}

const captureDir = process.env.BUTLER_SMOKE_SCREENSHOTS ?? join(tempDir, "screenshots");

/** One capture per theme; the first run and the workspace follow the system theme. */
async function captureThemes(client: CdpClient, name: string): Promise<void> {
  mkdirSync(captureDir, { recursive: true });
  for (const theme of captureCells(["light", "dark"] as const)) {
    await client.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
    await waitForExpression(client, `document.body.classList.contains('theme-dark') === ${theme === "dark"}`, `${name} ${theme} theme`);
    await waitForVisualSettle(client);
    if (smokeCapture) {
      const shot = await client.send<{ data: string }>("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(captureDir, `${name}-ko-${theme}.png`), Buffer.from(shot.data, "base64"));
    }
  }
  await client.send("Emulation.setEmulatedMedia", { features: [] });
}

async function waitForVisualSettle(client: CdpClient): Promise<void> {
  assert(await evaluateBoolean(client, `(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) =>
      animation.timeline === document.timeline && animation.effect?.getTiming().iterations !== Infinity
    ).map((animation) => animation.finished.catch(() => undefined)));
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    return true;
  })()`), "visual state settled");
}

/** The memory step needs a choice; off never downloads and is saved for Settings → Memory. */
async function verifyMemoryStep(client: CdpClient): Promise<void> {
  await waitForHeading(client, "지난 대화를 어떻게 찾을까요?");
  assert(await evaluateBoolean(client, "!document.querySelector('[data-memory-choice][aria-checked=true]')"), "no memory choice is preselected");
  await waitForExpression(client, "Boolean(document.querySelector('[data-memory-choice=on]')?.textContent?.includes('MB'))", "download size on the choice");
  await captureThemes(client, "first-run-memory-step");
  await evaluateBoolean(client, "(() => { document.querySelector('[data-memory-choice=off]')?.click(); return true; })()");
  // A fresh install offers Butler Vault next. 사용 안 함 asks once more; 취소 keeps the step, and 계속 turns it on.
  await waitForHeading(client, "버틀러 금고");
  await clickButton(client, "사용 안 함");
  await waitForHeading(client, "버틀러 금고를 쓰지 않을까요?");
  await clickButton(client, "취소");
  await waitForText(client, "이 컴퓨터는 키체인이 없어 마스터 비밀번호로 금고를 잠급니다.");
  assert(await evaluateBoolean(client, `(() => {
    const inputs = Array.from(document.querySelectorAll('[data-first-run-screen="vault"] input[type=password]'));
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
    for (const input of inputs) {
      setter?.call(input, "butler-smoke-vault-1");
      input.dispatchEvent(new InputEvent("input", { bubbles: true }));
    }
    return inputs.length === 2;
  })()`), "both vault password fields typed");
  await clickButton(client, "계속");
  await waitForText(client, "버틀러 금고 설정이 완료되었습니다. 앞으로 사용자의 정보를 안전하게 보관합니다.");
  await clickButton(client, "계속");
  await waitForHeading(client, "어떤 AI와 일할까요?");
  const config = JSON.parse(readFileSync(join(dataDir, "butler.config.json"), "utf8")) as { memory?: { embeddings?: string } };
  assert(config.memory?.embeddings === "off", "memory choice saved as off");
  assert(!existsSync(join(dataDir, "cache", "models")), "no memory model download without the choice");
}

/** Settings → Memory carries the same switch, off after the first-run choice. */
async function verifyMemorySettings(main: CdpClient): Promise<void> {
  await clickButton(main, "설정");
  const client = await connectToSettingsWindow(electronDebugPort);
  await clickButton(client, "기억");
  await waitForExpression(client, "document.querySelector('[data-settings-section-id=memory-model] [role=switch]')?.getAttribute('aria-checked') === 'false'", "memory model switch off");
  await evaluateBoolean(client, "(() => { document.querySelector('[data-settings-section-id=memory-model]')?.scrollIntoView({ block: 'center' }); return true; })()");
  await captureThemes(client, "settings-memory-model-switch"); client.close();
}

async function verifyConnection(cdp: CdpClient): Promise<void> {
  // Other (OpenAI-compatible) against a stub server: the one path that needs
  // no network account, so the smoke stays offline.
  await clickButton(cdp, "다른 서비스 8개");
  const otherClicked = await evaluateBoolean(
    cdp,
    "(() => { const tile = document.querySelector('[data-card-id=\"other\"]'); tile?.click(); return Boolean(tile); })()",
  );
  assert(otherClicked, "Other (OpenAI-compatible) tile is missing");
  await waitForHeading(cdp, "어떤 모델을 쓸까요?");
  // Models found on this computer come first; the typed server is then its own choice.
  await evaluateBoolean(cdp, "(() => { document.querySelector('[data-model-key=\"server\"]')?.click(); return true; })()");
  await fillInput(cdp, "#first-run-server-url", `http://127.0.0.1:${stubModelPort}/v1`);
  await clickButton(cdp, "연결");
  await waitForHeading(cdp, "OpenAI 호환 서버");
  await waitForText(cdp, stubModelId);
  await clickButton(cdp, "다음");
  // The stub's /v1/models reports no context size, so the model registers without one.
  // The isolated HOME has no AI tool data, so the import screen never shows.
  const failed = "document.body.innerText.includes('연결을 마치지 못했습니다')";
  await waitForExpression(cdp, `document.querySelector('[data-first-run-screen=learn]') !== null || ${failed}`, "profile building after the connection");
  assert(!(await evaluateBoolean(cdp, failed)), "OpenAI-compatible server connection failed");
  assert(await evaluateBoolean(cdp, `window.butlerApp.getModelCatalog().then((result) => { if (result?.ok !== true) throw new Error("getModelCatalog failed: " + result?.error?.code); const catalog = result.data; return [...(catalog.models ?? []), ...catalog.providers.flatMap((provider) => provider.models)].some((model) => model.model_id === ${JSON.stringify(stubModelId)} && model.context_window_tokens == null); })`),
    "OpenAI-compatible model registers without a context size");
  await walkToReady(cdp);
  const replyLanguage = await chooseReplyLanguage(cdp, () => walkToReady(cdp));
  await clickButton(cdp, "시작하기");
  await waitForExpression(
    cdp,
    `document.querySelector(${JSON.stringify(firstRunSelector)}) === null && document.querySelector('[data-test-class="workspace"]') !== null`,
    "workspace after first-run completion",
  );
  assert(await evaluateBoolean(cdp, "document.querySelector('[data-test-class~=rail-butler]')?.getAttribute('aria-current') === 'page' && document.querySelector('[data-test-class=mac-window]')?.getAttribute('data-left-open') === 'false'"),
    "the first run ends in the 버틀러 conversation with the list column hidden");
  // The connect step already showed the connection: no late toast greets the workspace.
  await waitForVisualSettle(cdp);
  await captureThemes(cdp, "first-run-landing");
  assert(!(await evaluateBoolean(cdp, "[...document.querySelectorAll('[data-sonner-toast]')].some((toast) => toast.textContent?.includes('연결했습니다'))")),
    "no connected toast after first-run");
  await verifyReplyLanguageSaved(cdp, replyLanguage);
  await verifyMemorySettings(cdp);
}

try {
  await main();
} catch (error) {
  const details = output.join("").trim();
  const message = error instanceof Error ? error.message : String(error);
  throw new Error(details ? `${message}\n${details}` : message, { cause: error });
} finally {
  (cdp as CdpClient | null)?.close();
  if (electronProcess) await stopElectronChild(electronProcess);
  (stubModelServer as HttpServer | null)?.close();
  if (appServerPort !== null) await cleanupOwnedPort(appServerPort, ownedListenerPids);
  rmSync(tempDir, { recursive: true, force: true });
}
