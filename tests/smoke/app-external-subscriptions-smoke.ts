// Real App on a stub agent: external subscription CLIs in the model picker, Settings > Models, and chat.
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Page } from "playwright";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { launchSmokeBrowser, runSmokeCases } from "../support/smoke-browser.ts";
import { getAppCopy, reasoningEffortLabel } from "../../packages/butler-i18n/src/index.ts";

const CELLS = captureCells(["en", "ko"].flatMap((locale) =>
  ["light-desktop", "dark-desktop", "light-mobile", "dark-mobile"].map((look) => `${locale}-${look}`)));
const out = process.env.BUTLER_EXTERNAL_SUBSCRIPTIONS_SHOTS;
if (smokeCapture && out) mkdirSync(out, { recursive: true });
let copy = getAppCopy("en-US");

async function capture(page: Page, cell: string, name: string): Promise<void> {
  if (!smokeCapture || !out) return;
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path: join(out, `${cell}-${name}.png`) });
}

function shellQuote(value: string): string {
  return `'${value.replaceAll("'", "'\\''")}'`;
}

function createFakeClis(): { dir: string; stateDir: string; claudeBin: string; agyBin: string } {
  const dir = mkdtempSync(join(tmpdir(), "butler-external-clis-"));
  const stateDir = join(dir, "state");
  mkdirSync(stateDir, { recursive: true });
  const quotedState = shellQuote(stateDir);
  const claudeBin = join(dir, "claude");
  const agyBin = join(dir, "agy");

  writeFileSync(
    claudeBin,
    `#!/bin/sh
STATE=${quotedState}
case "$1" in
  --version)
    [ -f "$STATE/claude-version" ] || exit 127
    printf '%s (Claude Code)\\n' "$(cat "$STATE/claude-version")"
    exit 0
    ;;
  auth)
    case "$2" in
      status)
        logged=$(cat "$STATE/claude-login" 2>/dev/null || echo false)
        printf '{"loggedIn":%s}\\n' "$logged"
        exit 0
        ;;
      login)
        printf 'Opening browser to sign in…\\n'
        printf "If the browser didn't open, visit:\\n"
        printf '\\033]8;;https://claude.ai/oauth/authorize?smoke=1\\007https://claude.ai/oauth/authorize?smoke=1\\033]8;;\\007\\n'
        while [ ! -f "$STATE/approve" ]; do
          sleep 0.1
        done
        printf 'true' > "$STATE/claude-login"
        exit 0
        ;;
    esac
    ;;
  -p)
    printf '%s\\n' "$@" >> "$STATE/claude-argv"
    logged=$(cat "$STATE/claude-login" 2>/dev/null || echo false)
    if [ "$logged" = "true" ]; then
      IFS= read -r line || true
      printf '%s\\n' "$line" | tee -a "$STATE/claude-stdin" >/dev/null
      printf '{"type":"system","subtype":"init","session_id":"s1","claude_code_version":"%s"}\\n' "$(cat "$STATE/claude-version")"
      printf '{"type":"result","subtype":"success","result":"ok","session_id":"s1"}\\n'
      exit 0
    fi
    printf 'Not logged in. Please sign in first.\\n'
    exit 1
    ;;
esac
exit 1
`,
    "utf8",
  );
  writeFileSync(
    agyBin,
    `#!/bin/sh
STATE=${quotedState}
case "$1" in
  --version)
    [ -f "$STATE/agy-version" ] || exit 127
    cat "$STATE/agy-version"
    printf '\\n'
    exit 0
    ;;
  login)
    if [ "$2" = "--status" ]; then
      logged=$(cat "$STATE/agy-login" 2>/dev/null || echo false)
      [ "$logged" = "true" ] && exit 0
      exit 1
    fi
    ;;
  models)
    printf 'gemini-4-neon-low\\tGemini 4 Neon (Low)\\ngemini-4-neon-high\\tGemini 4 Neon (High)\\ngemini-pro-orchestrator\\tOrchestrator\\n'
    exit 0
    ;;
  acp)
    while IFS= read -r line; do
      printf '%s\\n' "$line" | tee -a "$STATE/agy-stdin" >/dev/null
      id=$(printf '%s\\n' "$line" | sed -n 's/.*"id":\\([0-9][0-9]*\\),.*/\\1/p')
      method=$(printf '%s\\n' "$line" | sed -n 's/.*"method":"\\([^"]*\\)".*/\\1/p')
      result='{}'
      case "$method" in
        session/new)
          session="agy-$$"
          printf '%s' "$session" > "$STATE/agy-session"
          result=$(printf '{"sessionId":"%s"}' "$session")
          ;;
        session/prompt)
          printf '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}\\n'
          result='{"stopReason":"end_turn"}'
          ;;
      esac
      [ -n "$id" ] && printf '{"jsonrpc":"2.0","id":%s,"result":%s}\\n' "$id" "$result"
    done
    exit 0
    ;;
esac
exit 1
`,
    "utf8",
  );
  chmodSync(claudeBin, 0o755);
  chmodSync(agyBin, 0o755);

  writeFileSync(join(stateDir, "claude-version"), "2.1.299", "utf8");
  writeFileSync(join(stateDir, "claude-login"), "false", "utf8");
  writeFileSync(join(stateDir, "agy-version"), "1.5.0", "utf8");
  writeFileSync(join(stateDir, "agy-login"), "false", "utf8");

  return { dir, stateDir, claudeBin, agyBin };
}

async function expandComposer(page: Page): Promise<void> {
  const preview = page.locator('[data-slot="composer-compact-preview"]');
  await page.locator('[data-slot="composer-compact-preview"]:visible, [data-test-class="model-button"]:visible').first().waitFor();
  if (await preview.isVisible()) await preview.click();
}

async function sendPrompt(page: Page, text: string): Promise<void> {
  await expandComposer(page);
  const editor = page.locator('[contenteditable="true"]');
  await editor.waitFor();
  await editor.fill(text);
  await page.locator('[data-test-class="composer-send-button"]').click();
}

async function verifyPickerBeforeSignIn(page: Page, url: string, cell: string): Promise<void> {
  await page.goto(url);
  await expandComposer(page);
  const modelButton = page.locator('[data-test-class="model-button"]');
  await modelButton.waitFor();
  await modelButton.click();
  await page.locator('[data-slot="filtered-select-popover"]').waitFor();
  assert.equal(await page.getByText(copy.composer.externalModel("Claude Opus")).count(), 0);
  const connectButton = page.getByRole("button", { name: copy.composer.connectExternal, exact: true });
  await connectButton.waitFor();
  await capture(page, cell, "picker-before-signin");
  await connectButton.click();
}

async function verifySettingsSetup(
  page: Page,
  stateDir: string,
  cell: string,
): Promise<void> {
  const section = page.locator('[data-settings-section-id="my-subscriptions"]');
  await section.waitFor();
  await section.scrollIntoViewIfNeeded();
  const subCopy = copy.settings.mySubscriptions;
  const claudeRow = section.locator('[data-external-cli-id="claude-subscription"]');
  const agyRow = section.locator('[data-external-cli-id="agy"]');

  // Update-required agy row and signed-out Claude row.
  await claudeRow.getByText(`${subCopy.status.signed_out} · ${subCopy.version("2.1.299")}`, { exact: true }).waitFor();
  await claudeRow.getByText(subCopy.claudePolicy, { exact: true }).waitFor();
  await agyRow.getByText(`${subCopy.status.update_required} · ${subCopy.version("1.5.0")}`, { exact: true }).waitFor();
  await agyRow.getByText(subCopy.minVersion("1.5.28"), { exact: true }).waitFor();
  await agyRow.getByRole("button", { name: "agy update", exact: true }).waitFor();
  await agyRow.getByRole("button", { name: subCopy.recheck, exact: true }).waitFor();
  if (cell.endsWith("-desktop")) {
    for (const row of await section.locator("[data-external-cli-id]").all()) {
      const title = await row.locator("p:not([data-slot])").first().boundingBox();
      const button = await row.locator("button").first().boundingBox();
      assert(title && button && Math.abs((title.y + title.height / 2) - (button.y + button.height / 2)) <= 1,
        "External CLI action should center within 1px of the title");
    }
  }
  await capture(page, cell, "signed-out");

  // Bump agy to 1.5.28 (still signed out) and recheck: shows agy login copy button + recheck.
  writeFileSync(join(stateDir, "agy-version"), "1.5.28", "utf8");
  await agyRow.getByRole("button", { name: subCopy.recheck, exact: true }).click();
  await agyRow.getByText(`${subCopy.status.signed_out} · ${subCopy.version("1.5.28")}`, { exact: true }).waitFor();
  await agyRow.getByText(subCopy.agySignIn, { exact: true }).waitFor();
  await agyRow.getByRole("button", { name: "agy login", exact: true }).waitFor();
  await agyRow.getByRole("button", { name: subCopy.recheck, exact: true }).waitFor();
  await capture(page, cell, "agy-signed-out");

  // Claude login pending: openSignIn + copyUrl + cancel.
  await claudeRow.getByRole("button", { name: subCopy.signIn, exact: true }).click();
  await claudeRow.getByText(subCopy.pending, { exact: true }).waitFor();
  await claudeRow.getByRole("button", { name: subCopy.openSignIn, exact: true }).waitFor();
  const copyUrlButton = claudeRow.getByRole("button", {
    name: subCopy.copyUrl,
    exact: true,
    disabled: false,
  });
  await copyUrlButton.waitFor();
  assert.equal(await copyUrlButton.isDisabled(), false);
  await capture(page, cell, "pending");

  // Approve Claude sign-in and sign in agy: both rows turn Ready.
  writeFileSync(join(stateDir, "approve"), "1", "utf8");
  await claudeRow.getByText(`${subCopy.status.ready} · ${subCopy.version("2.1.299")}`, { exact: true }).waitFor();
  writeFileSync(join(stateDir, "agy-login"), "true", "utf8");
  await agyRow.getByRole("button", { name: subCopy.recheck, exact: true }).click();
  await agyRow.getByText(`${subCopy.status.ready} · ${subCopy.version("1.5.28")}`, { exact: true }).waitFor();
  await capture(page, cell, "ready");
}

async function verifyAddModelProviders(page: Page): Promise<void> {
  await page.locator('[data-test-class="settings-model-management-button"]').click();
  await page.locator('[data-settings-section-id="registered-models"]')
    .getByRole("button", { name: copy.settings.modelManagement.addButton, exact: true }).click();
  await page.locator('[data-test-class="model-add-provider-select"]').click();
  await page.getByRole("option").first().waitFor();
  assert.equal(await page.getByRole("option", { name: "Claude", exact: true }).count(), 0);
  assert.equal(await page.getByRole("option", { name: "Gemini (Antigravity)", exact: true }).count(), 0);
}

type AcpRequest = {
  method: string;
  params: { sessionId?: string; value?: string; prompt?: { text: string }[] };
};

function readAcpRequests(path: string): AcpRequest[] {
  return readFileSync(path, "utf8").trimEnd().split("\n").map((line) => JSON.parse(line));
}

async function verifyPickerAgentLabels(page: Page, url: string, stateDir: string): Promise<void> {
  const titles = page.locator('[data-slot="filtered-select-group-title"]');
  const search = page.locator('[data-test-class="filtered-select-search"]');
  const claudeItem = page.locator('[data-slot="filtered-select-item"]', {
    hasText: copy.composer.externalModel("Claude Opus"),
  });
  const agyItem = page.locator('[data-slot="filtered-select-item"]', {
    hasText: copy.composer.externalModel("Gemini 4 Neon"),
  });
  const openAgents = async () => {
    await page.goto(url);
    await expandComposer(page);
    await page.locator('[data-test-class="model-button"]').click();
    await page.getByRole("button", { name: copy.composer.mySubscriptions, exact: true }).first().click();
    await claudeItem.waitFor();
  };

  writeFileSync(join(stateDir, "agy-login"), "false", "utf8");
  await openAgents();
  assert.deepEqual(await titles.allTextContents(), ["Claude"]);

  writeFileSync(join(stateDir, "agy-login"), "true", "utf8");
  await openAgents();
  await agyItem.waitFor();
  assert.deepEqual(await titles.allTextContents(), ["Claude", "Gemini (Antigravity)"]);

  await search.fill("opus");
  await agyItem.waitFor({ state: "hidden" });
  assert.deepEqual(await titles.allTextContents(), ["Claude"]);

  await search.fill("no-such-model");
  await page.getByText(copy.composer.noModels, { exact: true }).waitFor();
  assert.deepEqual(await titles.allTextContents(), []);
}

async function verifyPickerAndChat(
  page: Page,
  url: string,
  stateDir: string,
  cell: string,
): Promise<void> {
  await page.goto(url);
  await expandComposer(page);
  const modelButton = page.locator('[data-test-class="model-button"]');
  await modelButton.waitFor();
  await modelButton.click();
  await page.getByText(copy.composer.mySubscriptions, { exact: true }).first().waitFor();
  assert.equal(await page.getByRole("button", { name: copy.composer.connectExternal, exact: true }).count(), 0);

  const claudeItem = page.locator('[data-slot="filtered-select-item"]', {
    hasText: copy.composer.externalModel("Claude Opus"),
  });
  const agyItem = page.locator('[data-slot="filtered-select-item"]', {
    hasText: copy.composer.externalModel("Gemini 4 Neon"),
  });
  await claudeItem.waitFor();
  await agyItem.waitFor();
  await page.getByRole("button", { name: copy.composer.mySubscriptions, exact: true }).first().click();
  await claudeItem.hover();
  const tooltip = page.getByRole("tooltip").filter({ hasText: copy.composer.subscriptionLimited });
  if (cell.endsWith("-mobile")) {
    await page.waitForTimeout(500);
    assert.equal(await tooltip.count(), 0);
  } else {
    await tooltip.first().waitFor();
  }
  await capture(page, cell, "picker");

  const high = reasoningEffortLabel("high", cell.startsWith("ko-") ? "ko-KR" : "en-US");
  const highOption = page.locator('[data-slot="filtered-select-popover"]')
    .getByRole("button", { name: high, exact: true });
  const answers = page.locator('[data-test-class="message-body"]').getByText("ok", { exact: true });
  const agyLog = join(stateDir, "agy-stdin");

  await agyItem.click();
  await highOption.click();
  await sendPrompt(page, "first external turn");
  await answers.nth(0).waitFor({ timeout: 30_000 });
  const first = readAcpRequests(agyLog);
  assert(first.some((request) => request.method === "session/new"));
  assert.equal(first.find((request) => request.method === "session/set_config_option")?.params.value, "gemini-4-neon-high");
  const notice = page.locator('[data-test-class="external-agent-notice"]');
  await notice.first().waitFor();
  assert.equal(await notice.count(), 1);
  await notice.getByText(copy.conversation.externalNotice.text, { exact: true }).waitFor();
  await notice.getByRole("button", { name: copy.conversation.externalNotice.more, exact: true }).click();
  await page.getByText(copy.conversation.externalNotice.heading, { exact: true }).waitFor();
  for (const item of copy.conversation.externalNotice.items) {
    await page.getByText(item, { exact: true }).waitFor();
  }
  await capture(page, cell, "external-notice");
  await page.keyboard.press("Escape");

  await expandComposer(page);
  await modelButton.click();
  await claudeItem.click();
  await highOption.click();
  await sendPrompt(page, "second external turn");
  await answers.nth(1).waitFor({ timeout: 30_000 });
  const argv = readFileSync(join(stateDir, "claude-argv"), "utf8").trimEnd().split("\n");
  assert.equal(argv[argv.indexOf("--model") + 1], "opus");
  assert.equal(argv[argv.indexOf("--effort") + 1], "high");
  assert(!argv.includes("--resume"));
  assert.equal(await notice.count(), 1);

  await expandComposer(page);
  await modelButton.click();
  await agyItem.click();
  await highOption.click();
  rmSync(agyLog);
  await sendPrompt(page, "third external turn");
  await answers.nth(2).waitFor({ timeout: 30_000 });
  const third = readAcpRequests(agyLog);
  assert(!third.some((request) => request.method === "session/load"));
  assert(third.some((request) => request.method === "session/new"));
  assert(third.find((request) => request.method === "session/prompt")?.params.prompt?.[0]?.text.includes("## Conversation history"));
  const sessionId = readFileSync(join(stateDir, "agy-session"), "utf8");

  rmSync(agyLog);
  await sendPrompt(page, "fourth external turn");
  await answers.nth(3).waitFor({ timeout: 30_000 });
  const fourth = readAcpRequests(agyLog);
  assert.equal(fourth.find((request) => request.method === "session/load")?.params.sessionId, sessionId);
  const resumedPrompt = fourth.find((request) => request.method === "session/prompt")?.params.prompt?.[0]?.text;
  assert(resumedPrompt !== undefined && !resumedPrompt.includes("## Conversation history"));

  // Sign out Claude and send -> failure notice asks to sign in and offers Open Settings.
  await expandComposer(page);
  await modelButton.click();
  await claudeItem.click();
  await highOption.click();
  writeFileSync(join(stateDir, "claude-login"), "false", "utf8");
  await sendPrompt(page, "signed-out external turn");
  const failure = page.locator(".failure-notice");
  await failure.getByText(copy.conversation.failure.externalSignInRequired("Claude"), { exact: true }).waitFor({
    timeout: 30_000,
  });
  const openSettingsButton = failure.getByRole("button", {
    name: copy.conversation.failure.openSettings,
    exact: true,
  });
  await openSettingsButton.waitFor();
  await capture(page, cell, "chat-sign-in-required");
  await openSettingsButton.click();
}

async function verifyNotInstalled(page: Page, stateDir: string, cell: string): Promise<void> {
  const section = page.locator('[data-settings-section-id="my-subscriptions"]');
  await section.waitFor();
  rmSync(join(stateDir, "claude-version"));
  // Reload returns to the chat; its failure notice opens Settings again.
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.locator(".failure-notice").getByRole("button", { name: copy.conversation.failure.openSettings, exact: true }).click();
  await section.waitFor();
  await section.scrollIntoViewIfNeeded();
  const subCopy = copy.settings.mySubscriptions;
  const claudeRow = section.locator('[data-external-cli-id="claude-subscription"]');
  await claudeRow.getByText(subCopy.status.not_installed, { exact: true }).waitFor();
  assert.equal(await claudeRow.getByText(subCopy.claudePolicy, { exact: true }).count(), 0);
  await claudeRow.getByRole("button", { name: subCopy.installGuide, exact: true }).waitFor();
  await claudeRow.getByRole("button", { name: subCopy.recheck, exact: true }).waitFor();
  await capture(page, cell, "not-installed");
}

async function runCell(cell: string): Promise<void> {
  const [locale, theme, size] = cell.split("-") as [string, string, string];
  copy = getAppCopy(locale === "ko" ? "ko-KR" : "en-US");
  const viewport = size === "mobile"
    ? { width: 390, height: 844 }
    : { width: 1280, height: 800 };
  const fakes = createFakeClis();
  const server = await createNativeAppServer({
    uiRoot: resolve("packages/butler-app/client/ui/dist"),
    config: { user: { name: "Smoke", language: locale } },
    env: {
      BUTLER_CLAUDE_BIN: fakes.claudeBin,
      BUTLER_AGY_BIN: fakes.agyBin,
    },
  });
  const browser = await launchSmokeBrowser();
  try {
    await server.api("/settings", {
      method: "PATCH",
      body: JSON.stringify({ language: locale, appearance_theme: theme }),
    });
    const page = await browser.newPage({ viewport, reducedMotion: "reduce", deviceScaleFactor: smokeCapture ? 2 : 1 });
    await server.signIn(page);
    try {
      await verifyPickerBeforeSignIn(page, server.url, cell);
      await verifySettingsSetup(page, fakes.stateDir, cell);
      await verifyAddModelProviders(page);
      await verifyPickerAgentLabels(page, server.url, fakes.stateDir);
      await verifyPickerAndChat(page, server.url, fakes.stateDir, cell);
      await verifyNotInstalled(page, fakes.stateDir, cell);
    } catch (error) {
      await capture(page, cell, "failure");
      throw error;
    }
    console.log(JSON.stringify({ ok: true, cell }));
  } finally {
    await browser.close();
    await server.stop();
    rmSync(fakes.dir, { recursive: true, force: true });
  }
}

if (!(await runSmokeCases(CELLS, "BUTLER_EXTERNAL_SUBSCRIPTIONS_CELL", import.meta.path))) {
  const selected = process.env.BUTLER_EXTERNAL_SUBSCRIPTIONS_CELL;
  for (const cell of selected ? [selected] : CELLS) await runCell(cell);
}
