// Real App on a stub agent: external subscription CLIs in the model picker and Settings > Models.
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Page } from "playwright";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { launchSmokeBrowser, runSmokeCases } from "../support/smoke-browser.ts";
import { getAppCopy } from "../../packages/butler-i18n/src/index.ts";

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
  models)
    logged=$(cat "$STATE/agy-login" 2>/dev/null || echo false)
    [ "$logged" = "true" ] && exit 0
    exit 1
    ;;
esac
exit 1
`,
    "utf8",
  );
  chmodSync(claudeBin, 0o755);
  chmodSync(agyBin, 0o755);

  writeFileSync(join(stateDir, "claude-version"), "2.1.296", "utf8");
  writeFileSync(join(stateDir, "claude-login"), "false", "utf8");
  writeFileSync(join(stateDir, "agy-version"), "1.5.0", "utf8");
  writeFileSync(join(stateDir, "agy-login"), "true", "utf8");

  return { dir, stateDir, claudeBin, agyBin };
}

async function expandComposer(page: Page): Promise<void> {
  const preview = page.locator('[data-slot="composer-compact-preview"]');
  await page.locator('[data-slot="composer-compact-preview"]:visible, [data-test-class="model-button"]:visible').first().waitFor();
  if (await preview.isVisible()) await preview.click();
}

async function verifyPicker(page: Page, url: string, cell: string): Promise<void> {
  await page.goto(url);
  await expandComposer(page);
  const modelButton = page.locator('[data-test-class="model-button"]');
  await modelButton.waitFor();
  await modelButton.click();
  await page.getByText(copy.composer.mySubscriptions, { exact: true }).first().waitFor();
  const claudeItem = page.locator('[data-slot="filtered-select-item"]', {
    hasText: copy.composer.externalModel("Claude Sonnet 5.5"),
  });
  const agyItem = page.locator('[data-slot="filtered-select-item"]', {
    hasText: copy.composer.externalModel("Gemini 4 Neon High"),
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
      // 2. Composer model picker: "My subscriptions" group and tooltip.
      await verifyPicker(page, server.url, cell);

      // 3. Settings > Models, section my-subscriptions: signed-out and update-needed.
      const modelsUrl = new URL(server.url);
      modelsUrl.searchParams.set("settings", "models");
      await page.goto(modelsUrl.href, { waitUntil: "domcontentloaded" });
      const section = page.locator('[data-settings-section-id="my-subscriptions"]');
      await section.waitFor();
      await section.scrollIntoViewIfNeeded();
      const subCopy = copy.settings.mySubscriptions;
      await section.getByText(`${subCopy.status.signed_out} · ${subCopy.version("2.1.296")}`, { exact: true }).waitFor();
      await section.getByText(subCopy.claudePolicy, { exact: true }).waitFor();
      await section.getByText(`${subCopy.status.update_required} · ${subCopy.version("1.5.0")}`, { exact: true }).waitFor();
      await capture(page, cell, "signed-out");

      // 4. Click Sign in: pending text and enabled copy button.
      await section.getByRole("button", { name: subCopy.signIn, exact: true }).click();
      await section.getByText(subCopy.pending, { exact: true }).waitFor();
      const copyButton = section.getByRole("button", {
        name: copy.chatgptSignIn.copy,
        exact: true,
        disabled: false,
      });
      await copyButton.waitFor();
      assert.equal(await copyButton.isDisabled(), false);
      await capture(page, cell, "pending");

      // 5. Approve sign-in: Claude row turns Ready.
      writeFileSync(join(fakes.stateDir, "approve"), "1", "utf8");
      await section.getByText(`${subCopy.status.ready} · ${subCopy.version("2.1.296")}`, { exact: true }).waitFor();
      await capture(page, cell, "ready");

      // 6. Remove claude-version and reload: Claude row shows Not installed.
      rmSync(join(fakes.stateDir, "claude-version"));
      await page.reload({ waitUntil: "domcontentloaded" });
      await section.waitFor();
      await section.scrollIntoViewIfNeeded();
      await section.getByText(subCopy.status.not_installed, { exact: true }).waitFor();
      await capture(page, cell, "not-installed");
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
