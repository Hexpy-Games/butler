// Product renderer -> isolated native gateway; patterns use the durable storage format.
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Page } from "playwright";
import { getAppCopy } from "../../packages/butler-i18n/src";
import type { SettingsView } from "../../packages/butler-app/client/ui/src/app/types";
import { createNativeAppServer, type NativeAppServerHandle } from "../support/native-app-server";
import { installSmokeUiAssets } from "../support/smoke-ui-assets";
import { installMemoryDesktopBridge } from "../support/memory-desktop-bridge";
import { launchSmokeBrowser, runSmokeCases } from "../support/smoke-browser";

const output = process.env.BUTLER_SMOKE_EVIDENCE ?? mkdtempSync(join(tmpdir(), "butler-noticed-patterns-"));
process.env.BUTLER_SMOKE_EVIDENCE = output;
mkdirSync(output, { recursive: true });
const matrix = captureCells(["ko-light-1280", "ko-dark-1280", "ko-light-375", "ko-dark-375", "en-light-1280", "en-dark-1280", "en-light-375", "en-dark-375"]);
if (await runSmokeCases(matrix, "BUTLER_PATTERNS_CELL", import.meta.path, { isolate: true })) process.exit(0);
const cell = process.env.BUTLER_PATTERNS_CELL!;
const [language, theme, size] = cell.split("-") as ["ko" | "en", "light" | "dark", string];
const copy = getAppCopy(language === "ko" ? "ko-KR" : "en-US");
const data = process.env.BUTLER_DATA;
assert(data, "smoke needs isolated BUTLER_DATA");
seedPatterns(data);
const server = await createNativeAppServer({ butlerData: data, uiRoot: resolve(process.env.BUTLER_SMOKE_UI_ROOT ?? "packages/butler-app/client/ui/dist") });
const browser = await launchSmokeBrowser();
try {
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language, appearance_theme: theme }) });
  // Fail clearly if the supplied executable predates S3. No endpoint responses are faked.
  const initial = await server.api<{ revision: number; patterns: { id: string }[] }>("/memory/patterns");
  assert.equal(initial.patterns.length, 3);
  if (process.env.BUTLER_SMOKE_BASELINE_UI_ROOT) await captureBaseline(process.env.BUTLER_SMOKE_BASELINE_UI_ROOT);
  await server.api("/personalization", { method: "PATCH", body: JSON.stringify({ profiling: { mode: "basic" } }) });
  const context = await browser.newContext({ viewport: { width: Number(size), height: 960 }, colorScheme: theme, reducedMotion: "reduce" });
  await server.signIn(context);
  const page = await context.newPage();
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.goto(`${server.url}?settings=memory`);
  const section = page.locator('[data-settings-section-id="noticed-patterns"]');
  await section.locator('[data-test-class="pattern-row"]').nth(2).waitFor();
  assert.equal(await section.locator('[data-test-class="pattern-row"]').count(), 3);
  for (const text of [copy.settings.memory.patternDays(5), copy.settings.memory.patternWeeks(3), copy.settings.memory.patternMonths(3)])
    await section.getByText(`${text} · ${copy.settings.memory.patternCount(11)}`, { exact: true }).waitFor();
  await section.scrollIntoViewIfNeeded();
  await capture(page, "settings");
  await server.api("/personalization", { method: "PATCH", body: JSON.stringify({ profiling: { mode: "off" } }) });
  await page.reload();
  await section.locator('[data-test-class="pattern-row"]').nth(2).waitFor();
  await section.getByText(copy.settings.memory.profileBuildingOff, { exact: true }).waitFor();
  await section.scrollIntoViewIfNeeded();
  if (cell === "ko-light-1280") await capture(page, "settings-learning-off");
  const search = page.locator("#settings-navigation-search");
  if (!await search.isVisible()) await page.getByRole("button", { name: copy.settings.back, exact: true }).click();
  await search.fill(copy.settings.briefing.searchPlaces);
  await page.locator('[data-settings-section-id="briefing"] [data-setting-id="briefing-place"]').getByText(copy.settings.briefing.place, { exact: true }).waitFor();
  const proactive = page.locator('[data-settings-section-id="proactive"]');
  await proactive.scrollIntoViewIfNeeded();
  await capture(page, "general-proactive");
  const briefing = page.locator('[data-settings-section-id="briefing"]');
  await briefing.scrollIntoViewIfNeeded();
  await capture(page, "general-briefing");
  const pickerRects = await proactive.locator('[data-slot="time-picker"]').evaluateAll(nodes => nodes.map(node => {
    const rect = node.getBoundingClientRect();
    return { top: rect.top, left: rect.left, right: rect.right, width: rect.width };
  }));
  assert.equal(pickerRects.length, 2);
  assert(Math.abs(pickerRects[0].top - pickerRects[1].top) < 1, "quiet hours share one row");
  assert(pickerRects[0].right < pickerRects[1].left, "time fields have room for the dash");
  await installMemoryDesktopBridge(page, server);
  await checkControls(page, server);
  if (cell === "ko-light-1280") await checkBriefing(page, server);
  await page.goto(`${server.url}?settings=memory`);
  await installMemoryDesktopBridge(page, server);
  await checkUnmute(page, server);
  await checkDelete(page, server);
  if (language === "ko" && theme === "light" && size === "1280") {
    await checkConflict(page, server);
    while (await section.locator('[data-test-class="pattern-row"]').count()) await deleteFirst(page);
    await section.getByText(copy.settings.memory.patternsEmpty, { exact: true }).waitFor();
    await capture(page, "empty");
    await page.goto(`${server.url}?settings=general`);
    await proactive.getByRole("radiogroup").waitFor();
    assert.equal(await proactive.getByRole("radiogroup").count(), 1, "empty list keeps settings");
  }
  assert.deepEqual(errors, []);
  assert.equal(server.stubModelCalls.length, 0);
  console.log(JSON.stringify({ result: "PASS", cell, patterns: 3, modelCalls: 0, evidence: output }));
} finally { await browser.close(); await server.stop(); }

async function captureBaseline(root: string) {
  const page = await browser.newPage({ viewport: { width: Number(size), height: 960 }, colorScheme: theme, reducedMotion: "reduce" });
  try {
    await server.signIn(page);
    await installSmokeUiAssets(page, root);
    await page.route("**/*", route => new URL(route.request().url()).pathname === "/"
      ? route.fulfill({ contentType: "text/html", body: readFileSync(join(root, "index.html"), "utf8") }) : route.fallback());
    await page.goto(`${server.url}?settings=memory`);
    const section = page.locator('[data-settings-section-id="noticed-patterns"]');
    await section.locator('[data-test-class="pattern-row"]').nth(2).waitFor();
    await section.scrollIntoViewIfNeeded();
    await capture(page, "before-settings");
    await page.goto(`${server.url}?settings=general`);
    await page.locator('[data-settings-section-id="notifications"]').scrollIntoViewIfNeeded();
    await capture(page, "before-general");
  } finally { await page.close(); }
}

function seedPatterns(directory: string) {
  const folder = join(directory, "cognition/patterns");
  mkdirSync(folder, { recursive: true });
  const now = new Date().toISOString();
  const patterns = [5, 21, 95].map((days, index) => ({
    id: `pat_${crypto.randomUUID()}`, title: ["아침 소식 확인", "주간 문서 정리", "월간 일정 검토"][index], intent: "정기적으로 확인하기",
    window: { days: ["mon", "tue", "wed", "thu", "fri"], start: "08:00", end: "09:00" },
    evidence: { count: 11, first_at: new Date(Date.now() - (days - 0.1) * 86_400_000).toISOString(), last_at: now },
    created_at: now, updated_at: now, proposed_at: null,
  }));
  writeFileSync(join(folder, "patterns.json"), JSON.stringify({ schema: "butler.cognition.patterns.v1", revision: 3, patterns, removed: [], bundles: [],
    muted_topics: [{ topic: "아침 소식", muted_at: now }] }));
}

async function capture(page: Page, name: string) {
  await page.evaluate(() => document.fonts.ready);
  await page.waitForFunction(() => document.getAnimations().every(animation => animation.timeline !== document.timeline || animation.effect?.getTiming().iterations === Infinity || animation.playState !== "running"));
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false, "no page overflow");
  if (smokeCapture) await page.screenshot({ path: join(output, `${name}-${cell}.png`), animations: "disabled" });
}

async function checkControls(page: Page, host: NativeAppServerHandle) {
  const research = page.getByRole("switch", { name: copy.settings.memory.researchAhead, exact: true });
  const researchOff = page.waitForResponse(response => response.url().endsWith("/settings") && response.request().method() === "PATCH");
  await research.click();
  assert.equal((await researchOff).status(), 200);
  assert.equal((await host.api<SettingsView>("/settings")).proactive_research_enabled, false);
  const browserDisabled = page.locator('[data-setting-id="proactive-browser"] [aria-disabled="true"]');
  await browserDisabled.hover();
  const tooltip = page.getByRole("tooltip", { name: copy.settings.memory.browserNeedsResearch, exact: true });
  await tooltip.waitFor();
  assert.equal(await tooltip.textContent(), copy.settings.memory.browserNeedsResearch);
  if (cell === "ko-light-1280") await capture(page, "settings-research-off");
  const researchOn = page.waitForResponse(response => response.url().endsWith("/settings") && response.request().method() === "PATCH");
  await research.click();
  assert.equal((await researchOn).status(), 200);
  for (const [value, label] of [["off", copy.settings.memory.proactiveOff], ["often", copy.settings.memory.proactiveOften]] as const) {
    const saved = page.waitForResponse(response => response.url().endsWith("/settings") && response.request().method() === "PATCH");
    await page.getByRole("radio", { name: label, exact: true }).click();
    assert.equal((await saved).status(), 200);
    assert.equal((await host.api<SettingsView>("/settings")).proactive_level, value);
    await page.waitForFunction(() => !document.querySelector('[role="radio"]:disabled'));
    if (value === "off") {
      await research.and(page.locator('[aria-disabled="true"]')).waitFor();
      await capture(page, "settings-proactive-off");
    }
    // Quiet hours remain enabled even when consolidation proposals are off.
    assert.equal(await page.locator('[data-setting-id="quiet-hours"] [aria-disabled="true"]').count(), 0);
  }
  for (const [label, key, expected] of [[copy.settings.memory.quietHoursStart, "quiet_hours_start", "22:01"], [copy.settings.memory.quietHoursEnd, "quiet_hours_end", "07:01"]] as const) {
    const minute = page.getByRole("group", { name: label, exact: true }).locator('[data-segment="minute"]');
    const saved = page.waitForResponse(response => response.url().endsWith("/settings") && response.request().method() === "PATCH");
    await minute.press("ArrowUp");
    assert.equal((await saved).status(), 200);
    assert.equal((await host.api<SettingsView>("/settings"))[key], expected);
    await page.waitForFunction(() => !document.querySelector('[role="radio"]:disabled'));
  }
}

async function checkBriefing(page: Page, host: NativeAppServerHandle) {
  const labels = copy.settings.briefing;
  const section = page.locator('[data-settings-section-id="briefing"]');
  const times = section.locator('[data-slot="time-picker"]');
  const add = section.getByRole("button", { name: labels.addTime, exact: true });
  const remove = section.getByRole("button", { name: labels.removeTime, exact: true });
  const toggle = section.getByRole("switch", { name: labels.enabled, exact: true });
  const place = section.locator('[data-setting-id="briefing-place"] [data-test-class="settings-searchable-select-trigger"]');
  const saved = async (action: () => Promise<void>) => {
    const response = page.waitForResponse(r => r.url().endsWith("/settings") && r.request().method() === "PATCH");
    await action();
    assert.equal((await response).status(), 200);
    return host.api<SettingsView>("/settings");
  };
  assert.equal(await remove.count(), 0);
  assert.deepEqual((await saved(() => add.click())).briefing_times, ["08:00", "11:00"]);
  const minute = times.nth(1).locator('[data-segment="minute"]');
  await minute.press("ArrowUp");
  assert.deepEqual((await host.api<SettingsView>("/settings")).briefing_times, ["08:00", "11:00"]);
  assert.deepEqual((await saved(() => add.focus())).briefing_times, ["08:00", "11:01"]);
  const hour = times.nth(1).locator('[data-segment="hour"]');
  await hour.press("ArrowDown");
  await hour.press("ArrowDown");
  await hour.press("ArrowDown");
  await times.nth(1).locator('[data-segment="minute"]').press("ArrowDown");
  await add.focus();
  await page.getByText(labels.duplicateTime, { exact: true }).waitFor();
  assert.deepEqual((await host.api<SettingsView>("/settings")).briefing_times, ["08:00", "11:01"]);
  assert.equal(await times.nth(1).locator('[data-segment="hour"]').getAttribute("aria-valuenow"), "11");
  assert.deepEqual((await saved(() => remove.last().click())).briefing_times, ["08:00"]);
  for (let count = 2; count <= 10; count++) assert.equal((await saved(() => add.click())).briefing_times.length, count);
  assert.equal(await add.isDisabled(), true);
  await add.hover();
  await page.getByRole("tooltip", { name: labels.timeLimit }).waitFor();
  await place.click();
  await page.getByLabel(labels.searchPlaces, { exact: true }).fill("서울");
  const city = page.getByText("서울, 대한민국", { exact: true });
  assert.equal((await saved(() => city.click())).briefing_place?.name, "서울");
  const before = await host.api<SettingsView>("/settings");
  const off = await saved(() => toggle.click());
  assert.equal(off.briefing_enabled, false);
  await page.waitForFunction(() => document.querySelectorAll('[data-setting-id="briefing-times"] [data-slot="time-picker"][data-disabled]').length === 10);
  assert.equal(await add.isDisabled(), true);
  assert.equal(await place.isDisabled(), true);
  assert.deepEqual(off.briefing_times, before.briefing_times);
  assert.deepEqual(off.briefing_place, before.briefing_place);
}

async function checkUnmute(page: Page, host: NativeAppServerHandle) {
  const row = page.locator('[data-test-class="muted-topic-row"]');
  await row.getByText("아침 소식", { exact: true }).waitFor();
  await row.scrollIntoViewIfNeeded();
  await capture(page, "settings-muted");
  const unmuted = page.waitForResponse(response => response.url().endsWith("/memory/pattern-topics/unmute") && response.request().method() === "POST");
  await row.getByRole("button", { name: copy.settings.memory.unmuteTopic("아침 소식"), exact: true }).click();
  assert.equal((await unmuted).status(), 200);
  assert.deepEqual((await host.api<{ muted_topics: string[] }>("/memory/patterns")).muted_topics, []);
  await row.waitFor({ state: "detached" });
  await page.waitForFunction(() => document.activeElement !== document.body);
  await capture(page, "settings-unmuted");
}

async function deleteFirst(page: Page) {
  const rows = page.locator('[data-test-class="pattern-row"]');
  const count = await rows.count();
  await rows.first().getByRole("button", { name: copy.common.delete, exact: true }).click();
  const dialog = page.getByRole("alertdialog", { name: copy.settings.memory.deletePatternTitle, exact: true });
  const deleted = page.waitForResponse(response => response.request().method() === "DELETE" && response.url().includes("/memory/patterns/"));
  await dialog.getByRole("button", { name: copy.common.delete, exact: true }).click();
  const response = await deleted;
  assert.equal(response.status(), 200);
  assert.equal(typeof response.request().postDataJSON().expected_revision, "number");
  await page.waitForFunction(count => document.querySelectorAll('[data-test-class="pattern-row"]').length === count - 1, count);
}

async function checkDelete(page: Page, host: NativeAppServerHandle) {
  const first = page.locator('[data-test-class="pattern-row"]').first();
  const title = await first.locator('[id^="pattern-text-"]').innerText();
  await first.getByRole("button", { name: copy.common.delete, exact: true }).click();
  const dialog = page.getByRole("alertdialog", { name: copy.settings.memory.deletePatternTitle, exact: true });
  await dialog.getByText(title, { exact: true }).waitFor();
  await dialog.getByText(copy.settings.memory.deletePatternBody, { exact: true }).waitFor();
  if (cell === "ko-light-1280") await capture(page, "delete-confirm");
  await dialog.getByRole("button", { name: copy.common.cancel, exact: true }).click();
  assert.equal((await host.api<{ patterns: unknown[] }>("/memory/patterns")).patterns.length, 3, "cancel preserves patterns");
  await deleteFirst(page);
  assert.equal((await host.api<{ patterns: unknown[] }>("/memory/patterns")).patterns.length, 2);
  await page.waitForFunction(() => document.querySelector('[data-test-class="pattern-row"]')?.contains(document.activeElement));
}

async function checkConflict(page: Page, host: NativeAppServerHandle) {
  const rows = page.locator('[data-test-class="pattern-row"]');
  await rows.first().getByRole("button", { name: copy.common.delete, exact: true }).click();
  const dialog = page.getByRole("alertdialog", { name: copy.settings.memory.deletePatternTitle, exact: true });
  await dialog.waitFor();
  const current = await host.api<{ revision: number; patterns: { id: string }[] }>("/memory/patterns");
  const last = current.patterns.at(-1)!;
  await host.api(`/memory/patterns/${last.id}`, { method: "DELETE", body: JSON.stringify({ expected_revision: current.revision }) });
  await page.locator(`[id="pattern-${last.id}"]`).waitFor({ state: "detached" });
  assert.equal(await rows.count(), 1, "memory event reloads the open list");
  const rejected = page.waitForResponse(response => response.request().method() === "DELETE" && response.url().includes("/memory/patterns/"));
  await dialog.getByRole("button", { name: copy.common.delete, exact: true }).click();
  assert.equal((await rejected).status(), 409);
  await page.getByText(copy.settings.memory.deleteFailed, { exact: true }).waitFor();
  assert.equal(await rows.count(), 1, "conflict keeps the remaining pattern");
}
