import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Page } from "playwright";
import { getAppCopy } from "../../packages/butler-i18n/src/index";
import { createNativeAppServer } from "../support/native-app-server";
import { waitBrowser } from "../support/browser-agent-app";
import { firstRunElectron } from "../support/first-run-electron";
import { openSettingsPage } from "../support/electron-settings-window";
import { firstRunStub } from "../support/first-run-stub";
import { nativeSmokeRuntime } from "../support/native-smoke-runtime";
import { settleFirstRun } from "../support/first-run-visual";
import { installIntroProbe, assertIntroIdle, assertOpening } from "../support/first-run-intro";
import { agreeToConsent, answer, atScreen, passWelcome, press, question, skipImport, walkToReady } from "../support/first-run-screens";
import { assertButlerConversation, backWhileChecking, consentStatusStaysPut, failureFillsColumn, firstCards, land, nameRules, pickAhead, resumeNameless, toneLine } from "../support/first-run-items";

const runtime = await nativeSmokeRuntime(import.meta.url);
if (runtime !== null) process.exit(runtime);
const firstRunCopy = { ko: getAppCopy("ko-KR").firstRun, en: getAppCopy("en-US").firstRun };
const output = resolve(process.env.BUTLER_SMOKE_SCREENSHOTS ?? process.env.TMPDIR ?? "/tmp");
mkdirSync(output, { recursive: true });
const measurements: unknown[] = [];
const fresh = { consent_version: null, accepted_at: null, completed_at: null };
const server = await createNativeAppServer({ onboardingComplete: false });
const stub = await firstRunStub(server);
let app: Awaited<ReturnType<typeof firstRunElectron>> | undefined;

async function externalOpens(): Promise<number> {
  return await app!.main<number>("globalThis.signInOpens.length");
}

async function signInTabs(page: Page): Promise<number> {
  return await page.evaluate(async () => {
    const bridge = (window as unknown as { butlerBrowser: { call(op: string): Promise<{ tabs: unknown[] }> } }).butlerBrowser;
    const state = await bridge.call("state");
    return state.tabs.length;
  });
}

const PARTS: Record<string, number> = { welcome: 0, consent: 0, name: 0, memory: 0, vault: 0, connect: 1, import: 1, learn: 2, place: 2, fork: 2, tone: 2, ready: 2 };
/** The name every first run types. */
const NAMES = { ko: "지수", en: "Jamie" };

async function capture(page: Page, name: string) {
  await settleFirstRun(page);
  assert.equal(await page.locator("[data-first-run-screen] [data-setup-mark]").count(), 1, "one Butler mark");
  assert.equal(await question(page).count(), 1, "one question at rest");
  const geometry = await page.evaluate(() => {
    const title = document.querySelector("[data-first-run-screen] h1")!.getBoundingClientRect();
    const mark = document.querySelector("[data-first-run-screen] [data-setup-mark]")!.getBoundingClientRect();
    return { viewport: [innerWidth, innerHeight], title: { x: title.x, y: title.y, width: title.width }, mark: [mark.x, mark.y, mark.width],
      overflow: document.documentElement.scrollWidth > innerWidth };
  });
  measurements.push({ name, ...geometry });
  writeFileSync(join(output, "measurements.json"), JSON.stringify(measurements, null, 2));
  if (smokeCapture) await page.screenshot({ path: join(output, `${name}.png`) });
  // A relaunched window has no emulated viewport yet; restore its natural size then.
  const viewport = page.viewportSize() ?? await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
  for (const width of captureCells([1440, 375])) {
    await page.setViewportSize({ width, height: 900 });
    await settleFirstRun(page);
    if (smokeCapture) {
      const theme = await server.api<{ appearance_theme: string }>("/settings");
      await page.screenshot({ path: join(output, `${name}-${theme.appearance_theme}-${width}.png`) });
    }
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false, `${name}: ${width} overflow`);
  }
  await page.setViewportSize(viewport);
  assert.equal(geometry.overflow, false, name);
  await assertDots(page);
}

/** A first run shows which of its three parts the screen belongs to. */
async function assertDots(page: Page) {
  const step = await page.locator("[data-first-run-screen]").getAttribute("data-first-run-screen");
  const lang = await page.locator("html").getAttribute("lang") === "ko-KR" ? "ko" : "en";
  assert.equal(await page.getByRole("img", { name: firstRunCopy[lang].part(PARTS[step!]! + 1), exact: true }).count(), 1, `${step}: its part`);
}

async function reset(page: Page, language: "ko" | "en", theme: "light" | "dark") {
  stub.state.oauthStatus = "pending"; stub.state.accountStatus = "signed_out"; stub.state.oauthError = ""; stub.state.holdCommit = false; stub.state.failCommit = false; stub.state.local = false;
  stub.state.importEmpty = false; stub.state.readiness = "ready"; stub.state.label = "person@example.test"; stub.state.memoryModel = "unset";
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language, appearance_theme: theme, onboarding: fresh, briefing_place: null }) });
  await server.api("/personalization", { method: "PATCH", body: JSON.stringify({ profiling: { mode: "off" }, profile: { principal_name: "", preferred_address: "", butler_nickname: "" } }) });
  await page.reload();
  await page.locator("#first-run-language").selectOption(language);
}

async function reachProviders(page: Page, language: "ko" | "en", prefix?: string) {
  const copy = firstRunCopy[language];
  await passWelcome(page, copy);
  await agreeToConsent(page, copy, NAMES[language], prefix
    ? { name: () => capture(page, `${prefix}-name`), memory: () => capture(page, `${prefix}-memory`) } : {});
  assert.equal(await page.locator('[data-first-run-screen="import"]').count(), 0, "import follows the AI choice");
}

/** The last screen: the reply language starts from what is stored, else the screen's language; Start is still needed. */
async function confirmReady(page: Page, language: "ko" | "en", name: string) {
  const reply = page.locator("#first-run-reply-language:not(:disabled)");
  await atScreen(page, "ready");
  await reply.waitFor();
  const stored = await server.api<{ response_language: string; response_language_explicit: boolean }>("/personalization");
  assert.equal(await reply.inputValue(), stored.response_language_explicit ? stored.response_language : language, "reply language preselected");
  await capture(page, `after-${language}-ready-${name}`);
  await reply.selectOption(language === "ko" ? "en" : "ko");
  const before = await server.api<{ onboarding: { completed_at: string | null } }>("/settings");
  assert.equal(before.onboarding.completed_at, null, "ready still requires explicit completion");
}

async function finish(page: Page, language: "ko" | "en") {
  await press(page, firstRunCopy[language].readyStart);
  await page.locator('[data-test-class="workspace"]').waitFor();
  await page.locator('[data-test-class="first-run-setup"]').waitFor({ state: "detached" });
  await assertButlerConversation(page);
  const saved = await server.api<{ onboarding: { completed_at: string | null } }>("/settings");
  assert(saved.onboarding.completed_at, "completion is durable");
  const personalization = await server.api<{ response_language: string }>("/personalization");
  assert.equal(personalization.response_language, language === "ko" ? "en" : "ko");
}

/** The buttons of the screen's own action row. */
const actions = (page: Page, back: string) => question(page).getByRole("button", { name: back, exact: true }).locator("..")
  .locator('[data-slot="button-container"] button').allTextContents();

async function signInStates(page: Page, language: "ko" | "en", prefix: string) {
  const copy = firstRunCopy[language], shared = getAppCopy(language === "ko" ? "ko-KR" : "en-US");
  const before = await externalOpens(), starts = stub.state.started;
  const start = question(page).getByRole("button", { name: shared.chatgptPlan.continue, exact: true });
  await page.locator('[data-card-id="chatgpt"]').click();
  await start.waitFor();
  assert.equal(stub.state.started, starts, "tile selection starts no flow");
  assert.equal(await externalOpens(), before, "tile selection opens no browser");
  assert.equal(await page.getByRole("button", { name: copy.cancel, exact: true }).count(), 0);
  assert.equal(await page.getByRole("button", { name: copy.retry, exact: true }).count(), 0);
  assert.equal(await page.getByRole("button", { name: copy.back, exact: true }).count(), 1);
  assert.deepEqual(await actions(page, copy.back), [shared.chatgptPlan.continue], "one action signs in and connects");
  await capture(page, `${prefix}-signin-start`);
  await start.click();
  await page.getByRole("button", { name: shared.chatgptSignIn.copy, exact: true }).waitFor();
  assert.equal(stub.state.started, starts + 1);
  await waitBrowser(async () => await externalOpens() === before + 1, "explicit sign-in");
  assert.equal(await signInTabs(page), 0);
  assert.equal(await page.getByRole("button", { name: shared.chatgptSignIn.copy, exact: true }).count(), 1);
  const group = page.getByRole("button", { name: shared.chatgptSignIn.open, exact: true }).locator('..');
  assert.equal(await group.locator('button').last().innerText(), shared.chatgptSignIn.open);
  assert.deepEqual(await actions(page, copy.back), [copy.cancel]);
  await capture(page, `${prefix}-signin-waiting`);
  await page.getByRole("button", { name: shared.chatgptSignIn.copy, exact: true }).click();
  await page.getByRole("button", { name: shared.chatgptSignIn.copied, exact: true }).waitFor();
  await press(page, copy.cancel);
  await start.click();
  stub.state.oauthStatus = "failed"; stub.state.oauthError = "oauth_timeout";
  await page.getByText(shared.chatgptSignIn.timedOut, { exact: true }).waitFor();
  await capture(page, `${prefix}-signin-timedout`);
  stub.state.oauthError = "oauth_discovery_unavailable";
  await page.getByRole("button", { name: shared.chatgptSignIn.restart, exact: true }).click();
  await page.getByText(copy.signInDiscoveryOffline, { exact: true }).waitFor();
  assert.equal(stub.state.starts.at(-1)?.force, true);
  await capture(page, `${prefix}-signin-failed`);
  // Held, so the signed-in screen stays long enough to see before it moves on by itself.
  stub.state.holdCommit = true;
  stub.state.oauthError = ""; stub.state.oauthStatus = "completed";
  await page.getByRole("button", { name: shared.chatgptSignIn.restart, exact: true }).click();
  await page.getByRole("heading", { name: copy.readyTitle("ChatGPT"), exact: true }).waitFor();
  assert.equal(await page.getByRole("button", { name: copy.cancel, exact: true }).count(), 0);
  await capture(page, `${prefix}-signin-connected`);
  stub.state.holdCommit = false;
  await backKeepsConnection(page, language, () => page.getByRole("heading", { name: copy.readyTitle("ChatGPT"), exact: true }).waitFor());
  await skipImport(page, copy);
}

/** Back from the screen after a connection shows it still connected; Next goes on again. */
async function backKeepsConnection(page: Page, language: "ko" | "en", connected: () => Promise<void>) {
  const copy = firstRunCopy[language];
  await atScreen(page, "import");
  await press(page, copy.back);
  await atScreen(page, "connect");
  await connected();
  await press(page, copy.next);
  await atScreen(page, "import");
}

async function matrixCase(page: Page, language: "ko" | "en", theme: "light" | "dark") {
  const copy = firstRunCopy[language], prefix = `after-${language}-${theme}`;
  await reset(page, language, theme);
  // Idle first: capture() resizes the window for its phone/desktop shots, and every resize redraws the intro once.
  measurements.push({ name: `${prefix}-intro-idle`, ...await assertIntroIdle(page) });
  measurements.push({ name: `${prefix}-opening`, ...await assertOpening(page) });
  await capture(page, `${prefix}-welcome`);
  await passWelcome(page, copy);
  await atScreen(page, "consent");
  await capture(page, `${prefix}-consent`);
  await press(page, copy.back);
  await atScreen(page, "welcome");
  await waitBrowser(async () => await page.evaluate(() => document.activeElement?.id) === "first-run-start", "Back focuses Start");
  await reachProviders(page, language, prefix);
  await capture(page, `${prefix}-providers`);
  await signInStates(page, language, prefix);
  await answerStyle(page, language, language === "ko" && theme === "light");
  await confirmReady(page, language, "ChatGPT");
  await finish(page, language);
  if (smokeCapture) await page.screenshot({ path: join(output, `${prefix}-chat.png`) });
}

/** Everything after the import, every question answered; `checked` also looks at the single screens. */
async function answerStyle(page: Page, language: "ko" | "en", checked: boolean) {
  const copy = firstRunCopy[language];
  await atScreen(page, "learn");
  await capture(page, `after-${language}-learn`);
  if (checked) await pickAhead(page, copy, server, stub);
  await answer(page, copy.learnYes);
  await atScreen(page, "place");
  await question(page).getByText(copy.placeYes, { exact: true }).waitFor();
  await capture(page, `after-${language}-place`);
  await answer(page, copy.placeYes);
  await atScreen(page, "fork");
  await answer(page, copy.forkSetUp.title);
  await atScreen(page, "tone");
  await capture(page, `after-${language}-tone`);
  if (checked) await toneLine(page);
  await press(page, copy.next);
}

async function otherConnection(page: Page, language: "ko" | "en", theme: "light" | "dark", kind: "key" | "local" | "custom") {
  const copy = firstRunCopy[language], prefix = `after-${language}-${theme}`;
  await reset(page, language, theme);
  stub.state.local = kind === "local"; stub.state.localModels = 2;
  stub.state.importEmpty = language === "en" && theme === "dark" && kind === "custom";
  await reachProviders(page, language);
  const connected = () => page.getByText(copy.keyValid, { exact: true }).waitFor();
  if (kind === "key") {
    await page.locator('[data-card-id="claude"]').click();
    await capture(page, `${prefix}-key`);
    await page.locator("#first-run-api-key").fill("stub-api-key-for-smoke");
    await backKeepsConnection(page, language, connected);
    await reopenKeyCard(page, language);
  } else if (kind === "local") {
    // Other holds the local models; with a local server it is a top card and This computer is gone.
    assert.equal(await page.locator('[data-card-id="local"]').count(), 0, "no separate This computer card");
    await page.locator('[data-test-class="first-run-top-cards"] [data-card-id="other"]').click();
    await page.locator('[data-model-key]').first().waitFor();
    assert.equal(await page.locator('[data-model-key]').count(), stub.state.localModels + 1, "every local model plus the server choice");
    assert.equal(await page.locator("#first-run-server-url").count(), 0, "server form waits for the server choice");
    await capture(page, `${prefix}-local`);
    await press(page, copy.next);
    await backKeepsConnection(page, language, connected);
  } else {
    await page.locator('[aria-controls="first-run-more-providers"]').click();
    await page.locator('[data-card-id="other"]').click();
    await page.getByText(copy.localMissing, { exact: true }).waitFor();
    assert.equal(await page.locator('[data-model-key]').count(), 0, "no local models: the server form only");
    await capture(page, `${prefix}-custom`);
    const catalog = await server.api<ModelCatalog>("/model-catalog");
    const address = catalog.registered_models.find(model => model.model_ref === "local/stub")!.server_url;
    await page.locator("#first-run-server-url").fill(address!);
    await press(page, copy.customConnect);
    await page.locator('[data-model-key]').first().waitFor();
    await capture(page, `${prefix}-custom-models`);
    await press(page, copy.next);
    if (!stub.state.importEmpty) await backKeepsConnection(page, language, connected);
  }
  // With nothing to bring over the import screen never shows.
  if (!stub.state.importEmpty) {
    await atScreen(page, "import");
    await capture(page, `after-${language}-import-agents`);
    await skipImport(page, copy);
  }
  await walkToReady(page, copy, { learn: false, setUp: false });
  await confirmReady(page, language, kind === "key" ? copy.providerNames.claude : `${copy.providerNames.other}-${kind}`);
  // Import and the fork were skipped: no summary row for them (nothing happened, nothing shown).
  assert.equal(await page.getByText(copy.summary.rowAgents, { exact: true }).count(), 0, "skipped import has no summary row");
  assert.equal(await page.getByText(copy.toneRow, { exact: true }).count(), 0, "skipped setup has no tone row");
  await finish(page, language);
}

/** A connected key card opens its form again, ready for another key. */
async function reopenKeyCard(page: Page, language: "ko" | "en") {
  const copy = firstRunCopy[language];
  await press(page, copy.back);
  await atScreen(page, "connect");
  await press(page, copy.back);
  await page.locator('[data-card-id="claude"]').click();
  const key = page.locator("#first-run-api-key");
  await key.waitFor();
  assert.equal(await key.isEnabled(), true, "the key can be entered again");
  assert.equal(await key.inputValue(), "");
  await key.fill("stub-api-key-for-smoke-again");
}

type ModelCatalog = { registered_models: Array<{ model_ref: string; server_url?: string }> };

async function preparationStates(page: Page) {
  const copy = firstRunCopy.ko;
  await reset(page, "ko", "light");
  stub.state.readiness = "failed";
  await page.reload();
  await page.locator("#first-run-language").selectOption("ko");
  await page.locator('[data-test-class="first-run-prep-failed"]').waitFor();
  assert(await page.locator("#first-run-start").isDisabled(), "failed preparation blocks Start");
  assert.equal(await page.locator("#first-run-start").getAttribute("title"), copy.agreeBlocked);
  await capture(page, "after-preparation-failed");
  await failureFillsColumn(page);
  stub.state.readiness = "preparing";
  await page.getByRole("button", { name: copy.retry, exact: true }).click();
  await page.locator("#first-run-start:not(:disabled)").waitFor();
  await reachProviders(page, "ko");
  stub.state.label = "Smoke profile"; stub.state.oauthStatus = "profile_exists";
  await page.locator('[data-card-id="chatgpt"]').click();
  await press(page, getAppCopy("ko-KR").chatgptPlan.continue);
  await page.getByRole("heading", { name: copy.readyTitle("ChatGPT"), exact: true }).waitFor();
  assert.equal(await page.locator('[data-first-run-screen="import"]').count(), 0, "import waits for the connection");
  await capture(page, "after-finishing");
  stub.state.readiness = "ready";
  // The queued connection finishes by itself once setup is ready; nothing more is pressed.
  await skipImport(page, copy);
  await walkToReady(page, copy, { learn: false, setUp: false });
  await confirmReady(page, "ko", "queued");
  assert.equal(await page.getByText("Smoke profile", { exact: true }).count(), 0, "non-email profile labels are not accounts");
  await finish(page, "ko");
}

/** Relaunch with durable consent/connection, then trace every renderer frame from startup. */
async function resumeImport(page: Page) {
  await reset(page, "ko", "light");
  stub.state.local = true; stub.state.localModels = 1;
  await reachProviders(page, "ko");
  await page.locator('[data-card-id="other"]').click();
  await page.locator('[data-model-key][aria-checked="true"]').waitFor();
  await press(page, firstRunCopy.ko.next);
  await atScreen(page, "import");
  await capture(page, "before-resume-import");
  await app!.stop();
  stub.state.readiness = "preparing";
  const renderer = mkdtempSync(join(tmpdir(), "first-run-render-probe-"));
  const dist = resolve("packages/butler-app/client/ui/dist");
  cpSync(dist, renderer, { recursive: true });
  writeFileSync(join(renderer, "index.html"), readFileSync(join(dist, "index.html"), "utf8")
    .replace("<head>", '<head><script src="./first-render-probe.js"></script>'));
  writeFileSync(join(renderer, "first-render-probe.js"), `
    window.firstRunFrames = [];
    const sample = () => {
      const step = document.querySelector('[data-first-run-screen]')?.getAttribute('data-first-run-screen');
      if (step && window.firstRunFrames.at(-1) !== step) window.firstRunFrames.push(step);
    };
    new MutationObserver(sample).observe(document, {subtree:true, childList:true, attributes:true, attributeFilter:['data-first-run-screen']});
    const paint = () => { sample(); requestAnimationFrame(paint); };
    requestAnimationFrame(paint);
  `);
  try {
    app = await firstRunElectron(server, stub.url, "[data-first-run-screen]", {
      env: { BUTLER_APP_RENDERER_DIST: renderer },
    });
    page = app.page;
    await page.getByRole("heading", { name: firstRunCopy.ko.finishing, exact: true }).waitFor();
    await capture(page, "after-resume-preparing");
    const frames = () => page.evaluate(() => (window as unknown as { firstRunFrames: string[] }).firstRunFrames);
    assert.deepEqual(await frames(), ["connect"], "a saved connection waits for the agent");
    stub.state.readiness = "ready";
    await atScreen(page, "learn");
    await capture(page, "after-resume-ready");
    assert.deepEqual(await frames(), ["connect", "learn"], "saved connection resumes at profile building");
    measurements.push({ name: "resume-first-render", frames: await frames() });
    await resumeNameless(page, firstRunCopy.ko, server, stub, NAMES.ko);
    assert.equal((await server.api<{ onboarding: { completed_at: string | null } }>("/settings")).onboarding.completed_at, null);
    await press(page, firstRunCopy.ko.back);
    await page.getByText(firstRunCopy.ko.keyValid, { exact: true }).waitFor();
    assert.equal(await question(page).getByRole("button", { name: firstRunCopy.ko.next, exact: true }).isEnabled(), true, "resumed model connection survives Back");
    await capture(page, "after-resume-model-connected");
    await press(page, firstRunCopy.ko.next);
    await atScreen(page, "import");
  } finally {
    await app?.stop();
    rmSync(renderer, { recursive: true, force: true });
  }
  app = await firstRunElectron(server, stub.url);
  return app.page;
}

/** Settings → Memory carries the first-run switch; the smoke chose off. Light and dark captures. */
async function memorySettings(page: Page): Promise<Page> {
  const original = (await server.api<{ appearance_theme: string }>("/settings")).appearance_theme;
  for (const [index, theme] of ["light", "dark", original].entries()) {
    await server.api("/settings", { method: "PATCH", body: JSON.stringify({ appearance_theme: theme }) });
    await page.reload();
    await page.locator('[data-test-class="workspace"]').waitFor();
    const settings = await openSettingsPage(page);
    if (index === 2) return settings;
    await settings.getByRole("button", { name: "기억", exact: true }).click();
    const section = settings.locator('[data-settings-section-id="memory-model"]');
    const toggle = section.getByRole("switch", { name: firstRunCopy.ko.memoryChoice.on, exact: true });
    await toggle.waitFor();
    assert.equal(await toggle.getAttribute("aria-checked"), "false", "off after the first-run choice");
    await section.scrollIntoViewIfNeeded();
    if (smokeCapture) await settings.screenshot({ path: join(output, `after-settings-memory-model-ko-${theme}.png`) });
    await settings.close();
  }
  throw new Error("unreachable");
}

async function renewalAndRerun(page: Page) {
  const copy = firstRunCopy.ko, old = "2026-06-01T00:00:00Z";
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "ko", onboarding: { consent_version: 1, accepted_at: old, completed_at: old } }) });
  await page.reload();
  await page.locator("#first-run-consent-title").waitFor();
  for (const part of [1, 2, 3]) assert.equal(await page.getByRole("img", { name: copy.part(part), exact: true }).count(), 0, "consent renewal shows no parts");
  await press(page, copy.decline);
  await atScreen(page, "welcome");
  await passWelcome(page, copy);
  await agreeToConsent(page, copy, null);
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ onboarding: { completed_at: old } }) });
  await page.reload();
  await page.locator('[data-test-class="workspace"]').waitFor();
  const settings = await memorySettings(page), left = settings.waitForEvent("close");
  await settings.locator("#rerun-setup").click();
  await left;
  await page.locator("#first-run-start").waitFor();
  await settleFirstRun(page);
  if (smokeCapture) await page.screenshot({ path: join(output, "after-rerun.png") });
  const start = await page.locator("#first-run-start").boundingBox(), cancel = await page.getByRole("button", { name: copy.cancel, exact: true }).boundingBox();
  assert(start && cancel && Math.abs(start.y - cancel.y) < 1 && cancel.x < start.x, "Cancel then Start on one row");
  // Run setup again asks for no name: Agree leads to the AI list.
  await passWelcome(page, copy);
  await agreeToConsent(page, copy, null);
  await press(page, copy.back);
  await atScreen(page, "consent");
  await press(page, copy.back);
  await atScreen(page, "welcome");
  await press(page, copy.cancel);
  await page.locator('[data-test-class="workspace"]').waitFor();
  assert.equal(await page.locator("#first-run-start").count(), 0, "rerun cancellation returns to the App");
}

/** The landing at a phone width in dark and a desktop width in light; the desktop one goes on to use the first cards. */
async function landing(page: Page, width: number, theme: "light" | "dark") {
  const copy = firstRunCopy.ko;
  await page.setViewportSize({ width, height: width < 600 ? 844 : 800 });
  await reset(page, "ko", theme);
  stub.state.local = true; stub.state.localModels = 1;
  await reachProviders(page, "ko");
  await page.locator('[data-test-class="first-run-top-cards"] [data-card-id="other"]').click();
  await page.locator('[data-model-key][aria-checked="true"]').waitFor();
  await press(page, copy.next);
  await skipImport(page, copy);
  await walkToReady(page, copy, { learn: false, setUp: false });
  await page.locator("#first-run-reply-language:not(:disabled)").waitFor();
  const title = getAppCopy("ko-KR").interfaceTemplates.homeTitle;
  measurements.push({ name: `landing-${width}`, frames: await land(page, copy, `${NAMES.ko} 님, ${title}`) });
  await assertButlerConversation(page);
  if (smokeCapture) await page.screenshot({ path: join(output, `after-landing-${width}.png`) });
}

try {
  app = await firstRunElectron(server, stub.url, undefined, { env: { TZ: "Asia/Seoul" } });
  let page = app.page;
  await installIntroProbe(page);
  const module = `process.getBuiltinModule('module').createRequire(${JSON.stringify(resolve("packages/butler-app/client/electron/package.json"))})`;
  await app.main(`(()=>{globalThis.signInOpens=[];${module}('electron').shell.openExternal=async url=>{globalThis.signInOpens.push(url)}})()`);
  await page.clock.install();
  await page.setViewportSize({ width: 960, height: 710 });
  await reset(page, "ko", "light");
  await nameRules(page, firstRunCopy.ko, server, stub, NAMES.ko);
  for (const language of captureCells(["ko", "en"] as const)) for (const theme of captureCells(["light", "dark"] as const)) await matrixCase(page, language, theme);
  for (const language of ["ko", "en"] as const) for (const theme of ["light", "dark"] as const)
    for (const kind of ["key", "local", "custom"] as const) await otherConnection(page, language, theme, kind);
  await preparationStates(page);
  await consentStatusStaysPut(page, stub, (language) => reset(page, language, "light"));
  page = await resumeImport(page);
  // The relaunched window has no probe of the opening and the landing yet.
  await installIntroProbe(page);
  await renewalAndRerun(page);
  for (const width of captureCells([320, 375, 390, 430])) {
    await page.setViewportSize({ width, height: 710 });
    await reset(page, "en", "dark");
    if (width === 390) measurements.push({ name: "opening-390", ...await assertOpening(page) });
    await capture(page, `after-mobile-${width}-welcome`);
    await passWelcome(page, firstRunCopy.en);
    await atScreen(page, "consent");
    await capture(page, `after-mobile-${width}-consent`);
    await agreeToConsent(page, firstRunCopy.en, NAMES.en,
      { name: () => capture(page, `after-mobile-${width}-name`), memory: () => capture(page, `after-mobile-${width}-memory`) });
    await capture(page, `after-mobile-${width}-providers`);
  }
  writeFileSync(join(output, "measurements.json"), JSON.stringify(measurements, null, 2));
  assert.equal(server.stubModelCalls.length, 0, "setup makes no provider calls");
  await reset(page, "ko", "light");
  await reachProviders(page, "ko");
  await backWhileChecking(page, firstRunCopy.ko, server, stub);
  await landing(page, 390, "dark");
  await landing(page, 1280, "light");
  await firstCards(page, server, stub);
  console.log(JSON.stringify({ ok: true, transport: "Electron 44.5.1 / CDP / native gateway", captures: measurements.length, oauthStarts: stub.state.started, oauthCancels: stub.state.cancelled, modelCalls: server.stubModelCalls.length }));
} catch (error) {
  if (app) {
    await app.page.screenshot({ path: join(output, "failure.png") }).catch(() => {});
    console.log(JSON.stringify({ stub: stub.state, screen: await app.page.locator("body").innerText().catch(() => "closed") }));
  }
  throw error;
} finally { stub.state.holdCommit = false; stub.stop(); await app?.stop(); await server.stop(); }
