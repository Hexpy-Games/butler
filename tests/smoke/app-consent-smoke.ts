import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { launchSmokeBrowser, runSmokeCases } from "../support/smoke-browser.ts";
import { mkdirSync } from "node:fs";
import { resolve } from "node:path";
import { type Page } from "playwright";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { assertFirstRunContrast, assertFirstRunLayout } from "../support/first-run-visual.ts";
import { firstRunCopy } from "../../packages/butler-app/client/ui/src/app/firstRunSetup.ts";

const matrix = [...captureCells([320, 375, 768, 1280, 1440]).flatMap(width =>
  captureCells(["ko", "en"]).flatMap(language => captureCells(["light", "dark"]).flatMap(theme =>
    ["fresh", "renewal"].map(mode => `${width}-${language}-${theme}-${mode}`)))), "vault-update"];
if (await runSmokeCases(matrix, "BUTLER_CONSENT_CASE", import.meta.path)) process.exit(0);

const screenshots = resolve(process.env.BUTLER_SMOKE_SCREENSHOTS ?? process.env.TMPDIR ?? "/tmp", "consent");
let textNodes = 0;
let minimumContrast = Infinity;
mkdirSync(screenshots, { recursive: true });
// The vault offer stays open: a consent renewal must not raise the update prompt over setup.
// File secret store: Butler Vault is password-only and never touches this machine's keychain.
const server = await createNativeAppServer({ onboardingComplete: false, vaultUndecided: true, env: { BUTLER_SECRET_STORE: "file" } });
const browser = await launchSmokeBrowser();
const fresh = { consent_version: null, accepted_at: null, completed_at: null };

function assert(value: unknown, message: string): asserts value {
  if (!value) throw new Error(message);
}

async function screen(page: Page, name: string) {
  await page.locator(`[data-first-run-screen="${name}"]`).waitFor();
}

async function verifyConsent(page: Page, language: "ko" | "en", label: string) {
  const copy = firstRunCopy[language];
  await screen(page, "consent");
  await audit(page);
  await verifyIcons(page);
  assert(await page.locator('[role="listitem"]').count() === 4, "all four consent items");
  assert(await page.evaluate(() => document.activeElement?.id) === "first-run-consent-title", "heading receives focus");
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "no horizontal overflow");
  const scroll = page.locator('[data-test-class="setup-wizard-scroll"]');
  const scrollTop = await scroll.evaluate((node) => node.scrollTop);
  assert(scrollTop === 0, `consent starts at top (${label}: ${scrollTop})`);
  assert(await page.locator("#first-run-consent-title").evaluate((node) => {
    const style = getComputedStyle(node);
    return style.outlineStyle === "none" && style.boxShadow === "none";
  }), "programmatic heading focus has no ring");
  if (smokeCapture) await page.screenshot({ path: resolve(screenshots, `${label}-consent.png`) });
  await page.keyboard.press("Tab");
  assert(await page.getByRole("link", { name: copy.consentProviderLink }).evaluate((node) => node === document.activeElement), "provider link follows heading");
  assert(await page.getByRole("link", { name: copy.consentProviderLink }).evaluate((node) => node.scrollWidth <= node.clientWidth), "provider link text is not clipped");
  await page.keyboard.press("Tab");
  // A first run has Back before the footer's other content; a renewal has nowhere to go back to.
  const back = page.getByRole("button", { name: copy.back, exact: true });
  if (await back.count()) {
    assert(await back.evaluate((node) => node === document.activeElement), "Back follows link");
    await page.keyboard.press("Tab");
  }
  const retry = page.getByRole("button", { name: copy.memoryModel.retry, exact: true });
  if (await retry.count()) {
    assert(await retry.evaluate((node) => node === document.activeElement), "memory retry follows link");
    await page.keyboard.press("Tab");
  }
  assert(await page.getByRole("button", { name: copy.decline, exact: true }).evaluate((node) => node === document.activeElement), "Decline follows link and Back");
  await page.keyboard.press("Tab");
  assert(await page.getByRole("button", { name: copy.agree, exact: true }).evaluate((node) => node === document.activeElement), "Agree follows Decline");
  if (smokeCapture) await page.screenshot({ path: resolve(screenshots, `${label}-actions.png`) });
  for (const item of copy.consentItems) assert(await page.getByText(item.body, { exact: true }).count() === 1, "complete consent copy");
}

async function audit(page: Page) {
  await assertFirstRunLayout(page);
  const result = await assertFirstRunContrast(page);
  textNodes += result.nodes;
  minimumContrast = Math.min(minimumContrast, result.minimum);
}

/** Keyboard order: the language, the footer's help, then Start. */
async function verifyWelcome(page: Page, copy: typeof firstRunCopy.en) {
  assert(await page.locator("#first-run-name").count() === 0, "the welcome asks for the language only");
  await page.locator("#first-run-language").focus();
  await assertFirstRunLayout(page);
  await page.keyboard.press("Tab");
  const help = page.getByRole("link", { name: copy.learnMore, exact: true });
  if (!await help.evaluate((node) => node === document.activeElement)) {
    const retry = page.getByRole("button", { name: copy.memoryModel.retry, exact: true });
    assert(await retry.evaluate((node) => node === document.activeElement), "memory retry follows language when present");
    await page.keyboard.press("Tab");
  }
  assert(await help.evaluate((node) => node === document.activeElement), "footer help follows language and status");
  assert(await help.evaluate((node) => node.scrollWidth <= node.clientWidth), "footer help is not clipped");
  await page.keyboard.press("Tab");
  assert(await page.evaluate(() => document.activeElement?.id) === "first-run-start", "help then Start");
  assert(await page.locator("#first-run-start").evaluate((node) => getComputedStyle(node).boxShadow !== "none"), "keyboard focus ring visible");
}

/** Keyboard order on the name screen: the two names, Back, then Next. */
async function verifyNames(page: Page, copy: typeof firstRunCopy.en) {
  await audit(page);
  await page.locator("#first-run-name").fill("Jamie");
  await page.locator("#first-run-name").focus();
  await page.keyboard.press("Tab");
  assert(await page.evaluate(() => document.activeElement?.id) === "first-run-address", "Tab reaches the address");
  await page.keyboard.press("Tab");
  assert(await page.getByRole("button", { name: copy.back, exact: true }).evaluate((node) => node === document.activeElement), "Back follows the names");
  await page.keyboard.press("Tab");
  assert(await page.evaluate(() => document.activeElement?.id) === "first-run-name-next", "Next follows Back");
  await page.keyboard.press("Enter");
  await screen(page, "memory");
}

async function verifyIcons(page: Page) {
  const valid = await page.locator('[role="listitem"]').evaluateAll((items) => items.every((item) => {
    const slot = item.querySelector('[data-slot="icon-slot"]')!.getBoundingClientRect();
    const text = item.querySelector("p")!;
    const style = getComputedStyle(text);
    return Math.abs(slot.top - text.getBoundingClientRect().top) < 1 && Math.abs(slot.height - parseFloat(style.lineHeight)) < 1;
  }));
  assert(valid, "consent icons align to first body line");
  const firstLine = await page.locator('[data-first-run-screen="consent"] [role="list"] + * [data-slot="icon-slot"]').evaluate((slot) => {
    const text = slot.nextElementSibling!.querySelector("p")!;
    const glyph = slot.querySelector("svg")!.getBoundingClientRect();
    const lineCenter = text.getBoundingClientRect().top + parseFloat(getComputedStyle(text).lineHeight) / 2;
    return Math.abs(glyph.top + glyph.height / 2 - lineCenter) < 1;
  });
  assert(firstLine, "Notice icon centers in first line, including multi-line clauses");
}

async function runCase(width: number, language: "ko" | "en", theme: "light" | "dark", renewal: boolean) {
  const completed = "2026-06-01T00:00:00Z";
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language, appearance_theme: theme, onboarding: renewal ? { consent_version: 1, accepted_at: completed, completed_at: completed } : fresh }) });
  const context = await browser.newContext({ viewport: { width, height: width === 320 ? 568 : 800 }, locale: language, colorScheme: theme });
  await server.signIn(context);
  const page = await context.newPage();
  const copy = firstRunCopy[language];
  const label = `${width}-${language}-${theme}-${renewal ? "renewal" : "fresh"}`;
  await page.goto(server.url);
  if (!renewal) {
    await screen(page, "welcome");
    await audit(page);
    assert(await page.locator("[data-setup-mark]").count() === 1, "plain intro mark");
    assert(await page.locator("#first-run-start").evaluate((node) =>
      node !== document.activeElement && !node.matches(":focus-visible")), "fresh Start is not focused");
    if (smokeCapture) await page.screenshot({ path: resolve(screenshots, `${label}-welcome.png`) });
    await verifyWelcome(page, copy);
    await page.locator("#first-run-start").focus();
    await page.keyboard.press("Enter");
  }
  await verifyConsent(page, language, label);
  await page.getByRole("button", { name: copy.decline, exact: true }).click();
  await screen(page, "welcome");
  assert(await page.evaluate(() => document.activeElement?.id) === "first-run-start", "Decline focuses Start");
  const before = await server.api<{ onboarding: typeof fresh }>("/settings");
  assert(before.onboarding.consent_version === (renewal ? 1 : null), "Decline saves no agreement");
  await page.getByRole("button", { name: copy.start, exact: true }).click();
  await screen(page, "consent");
  await page.getByRole("button", { name: copy.agree, exact: true }).click();
  // A first run asks for the name next; a consent renewal goes to the AI list.
  await screen(page, renewal ? "connect" : "name");
  const saved = await server.api<{ onboarding: { consent_version: number; accepted_at: string; completed_at: string | null } }>("/settings");
  assert(saved.onboarding.consent_version === 2 && Boolean(Date.parse(saved.onboarding.accepted_at)), "agreement durable before connection");
  assert(saved.onboarding.completed_at === (renewal ? completed : null), "agreement preserves completion");
  if (!renewal) await verifyNames(page, copy);
  await page.getByRole("button", { name: copy.back, exact: true }).click();
  await screen(page, renewal ? "consent" : "name");
  await context.close();
}

/** An install that finished setup before this version: the workspace offers Butler Vault once, and 계속 turns it on. */
async function runVaultUpdate() {
  const completed = "2026-06-01T00:00:00Z";
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "ko", appearance_theme: "light", onboarding: { consent_version: 2, accepted_at: completed, completed_at: completed } }) });
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, locale: "ko", colorScheme: "light" });
  await server.signIn(context);
  const page = await context.newPage();
  await page.goto(server.url);
  const dialog = page.getByRole("dialog", { name: "버틀러 금고", exact: true });
  await dialog.getByText("이 컴퓨터는 키체인이 없어 마스터 비밀번호로 금고를 잠급니다.", { exact: true }).waitFor();
  await dialog.getByLabel("마스터 비밀번호", { exact: true }).fill("butler-smoke-vault-1");
  await dialog.getByLabel("비밀번호 확인", { exact: true }).fill("butler-smoke-vault-1");
  await dialog.getByRole("button", { name: "계속", exact: true }).click();
  await dialog.getByText("버틀러 금고 설정이 완료되었습니다. 앞으로 사용자의 정보를 안전하게 보관합니다.", { exact: true }).waitFor();
  await dialog.getByRole("button", { name: "계속", exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
  const vault = await server.api<{ state: string; unlock: string | null }>("/setup/butler-vault");
  assert(vault.state === "protected" && vault.unlock === "password", `vault on with the master password: ${JSON.stringify(vault)}`);
  await context.close();
}

try {
  let cases = 0;
  for (const width of captureCells([320, 375, 768, 1280, 1440])) {
    for (const language of captureCells(["ko", "en"] as const)) {
      for (const theme of captureCells(["light", "dark"] as const)) {
        for (const renewal of [false, true]) {
          if (process.env.BUTLER_CONSENT_CASE && process.env.BUTLER_CONSENT_CASE !== `${width}-${language}-${theme}-${renewal ? "renewal" : "fresh"}`) continue;
          await runCase(width, language, theme, renewal);
          cases += 1;
        }
      }
    }
  }
  if (!process.env.BUTLER_CONSENT_CASE || process.env.BUTLER_CONSENT_CASE === "vault-update") {
    await runVaultUpdate();
    cases += 1;
  }
  console.log(JSON.stringify({ ok: true, cases, textNodes, minimumContrast, screenshots, transport: "browser/native-app", modelCalls: server.stubModelCalls.length }));
} finally {
  try { await browser.close(); } finally { await server.stop(); }
}
