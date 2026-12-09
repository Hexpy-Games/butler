import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Locator, Page } from "playwright";
import { appCopy, setAppCopyLanguage } from "../../packages/butler-app/client/ui/src/app/copy.ts";
import { computerAuthUrl, computerFixtures, createComputersFake } from "../support/computers-fixtures.ts";
import { createNativeAppServer, type NativeAppServerHandle } from "../support/native-app-server.ts";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";
import { checkComputerSignInEvent } from "../support/computer-sign-in-event.ts";
import { captureRemovedComputer } from "../support/removed-computer-smoke.ts";

const language = process.env.COMPUTERS_SMOKE_LANGUAGE ?? "ko";
setAppCopyLanguage(language);
const copy = appCopy.computers;
const common = appCopy.common;
const widths = [320, 375, 390, 430, 768, 1440];
const fake = createComputersFake();
const environmentText = "APP_MODE=development\nLOG_LEVEL=info";
const variables = (dialog: Locator) => dialog.locator("#computer-environment-text");
const section = (page: Page) => page.locator('[data-settings-section-id="computers"]');
const button = (scope: Page | Locator, name: string) => scope.getByRole("button", { name, exact: true });
const addDialog = (page: Page) => page.locator('[data-test-class="computer-add-dialog"]');
const selectKeyFile = (dialog: Locator) => dialog.getByRole("radio", { name: appCopy.computers.form.authKeyFile, exact: true }).click();
const setupDialog = (page: Page) => page.locator('[data-test-class="computer-setup-dialog"]');
const aiDialog = (page: Page) => page.locator('[data-test-class="computer-ai-dialog"]');
const row = (page: Page, name: string) => section(page).locator('[data-test-class="computer-row"]').filter({ hasText: name });
const lastCall = (method: string, path: string) => fake.calls.findLast((call) => call.method === method && call.path === path);

async function openSettings(page: Page) {
  await button(page, appCopy.sidebar.settings).click();
  await button(page, appCopy.settings.sections.computers).click();
}

async function assertVisible(scope: Page | Locator, text: string) {
  const item = scope.getByText(text, { exact: true });
  await item.waitFor();
  assert(await item.isVisible(), text);
}

async function verifyLayouts(page: Page) {
  await button(section(page), copy.add).click();
  for (const width of widths) {
    await page.setViewportSize({ width, height: 900 });
    for (const area of [section(page), addDialog(page)]) {
      const fits = await area.evaluate((node) => node.scrollWidth <= node.clientWidth + 1);
      assert(fits, `Computers UI fits ${width}px`);
    }
  }
}

async function captureStates(page: Page, output: string, variant: string) {
  const { computers: copy, common } = appCopy;
  let captures = 0;
  async function screenshot(state: string, target: Locator) {
    await page.mouse.move(0, 0);
    await target.scrollIntoViewIfNeeded({ timeout: 10_000 });
    await page.evaluate(async () => {
      await document.fonts.ready;
      await new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
    });
    await page.getByRole("tooltip").waitFor({ state: "hidden" });
    if (smokeCapture) {
      const path = join(output, `${state}-${variant}.png`);
      await target.screenshot({ path, animations: "disabled", timeout: 10_000 });
      console.log(path);
      captures++;
    }
  }

  await assertVisible(section(page), copy.empty);
  await screenshot("A1-empty", section(page));
  await button(section(page), copy.add).click();
  const dialog = addDialog(page);
  const submit = button(dialog, copy.form.submit).and(dialog.locator('button[type="submit"]'));
  assert.equal(await variables(dialog).inputValue(), "");
  await screenshot("A3-form", dialog);
  const name = copy.form.namePlaceholder;
  const secondName = `${name} 2`;
  const setup = setupDialog(page);
  const steps = [
    ["host-key", "A5a-checking", copy.form.progress.checking],
    ["add", "A5b-registering", copy.form.progress.registering],
    ["start", "A5c-starting", copy.form.progress.starting],
  ] as const;
  for (const computerName of [name, secondName]) {
    if (computerName === secondName) await button(section(page), copy.add).click();
    await dialog.locator("#computer-name").fill(computerName);
    await dialog.locator("#computer-address").fill(copy.form.addressPlaceholder);
    await dialog.locator("#computer-folder").fill(copy.form.folderPlaceholder);
    await dialog.locator("#computer-port").fill("22");
    await selectKeyFile(dialog);
    await dialog.locator("#computer-key-file").fill(copy.form.keyFilePlaceholder);
    await variables(dialog).fill(environmentText);
    if (computerName === secondName) {
      await submit.click();
      await assertVisible(setup, copy.setup.modelTitle);
      await screenshot("S4-default-model-api-keys", setup);
      await button(setup, copy.setup.none).click();
      await setup.waitFor({ state: "hidden" });
      continue;
    }
    const holds = steps.map(() => Promise.withResolvers<void>());
    fake.holds = Object.fromEntries(steps.map(([step], index) => [step, holds[index]!.promise]));
    fake.nextModelState = "chatgpt_sign_in";
    try {
      await submit.click();
      for (const [index, [, state, label]] of steps.entries()) {
        await assertVisible(dialog.locator('[data-slot="dialog-footer"]').getByRole("status"), label);
        await screenshot(state, dialog);
        holds[index]!.resolve();
      }
      await assertVisible(setup, copy.setup.chatgptTitle);
      await screenshot("S1-chatgpt", setup);
      await button(setup, copy.setup.signIn).click();
      await assertVisible(setup, appCopy.chatgptSignIn.pending);
      await screenshot("S2-chatgpt-waiting", setup);
      fake.oauthStatus = "completed";
      await assertVisible(setup, copy.setup.modelTitle);
      await setup.getByRole("combobox", { name: copy.setup.modelField }).click();
      await page.getByRole("option", { name: "GPT-5.5 (ChatGPT)", exact: true }).click();
      await screenshot("S3-default-model", setup);
      await button(setup, copy.setup.save).click();
      await setup.waitFor({ state: "hidden" });
    } finally {
      for (const hold of holds) hold.resolve();
      fake.holds = {};
      fake.nextModelState = "ready";
      fake.oauthStatus = "pending";
    }
  }
  await button(row(page, secondName), copy.edit).click();
  await assertVisible(dialog, copy.form.editTitle);
  const environment = copy.form.environment;
  assert.equal(await variables(dialog).inputValue(), environmentText);
  const savedSecret = dialog.getByPlaceholder(environment.saved);
  assert.equal(await savedSecret.inputValue(), "");
  await screenshot("E2-edit", dialog);
  await dialog.getByRole("combobox", { name: copy.setup.modelField }).scrollIntoViewIfNeeded();
  await screenshot("E6-edit-default-model", dialog);
  await savedSecret.fill("example-only");
  await screenshot("E4-environment", dialog);
  const save = button(dialog, copy.form.save);
  await variables(dialog).fill("APP_MODE=development\nLOG_LEVEL");
  fake.failNext("edit", "computer_env_line_invalid", 2);
  await save.click();
  await assertVisible(dialog, copy.errors.environment.lineInvalid(2));
  assert.equal(await variables(dialog).evaluate((node) => node === document.activeElement), true);
  await screenshot("E5-environment-error", dialog);
  await variables(dialog).fill(environmentText);
  await savedSecret.fill("");
  fake.failNext("edit", "computer_host_different");
  await save.click();
  await assertVisible(dialog.locator('[data-settings-field]:has(#computer-address)'), copy.errors.otherComputer);
  await screenshot("E3-other-machine", dialog);
  await dialog.getByRole("combobox").first().click();
  await page.getByRole("option", { name: copy.model.options.chatgpt, exact: true }).click();
  await save.click();
  await dialog.waitFor({ state: "hidden" });
  const ai = aiDialog(page);
  await button(ai, appCopy.chatgptPlan.continue).click();
  await assertVisible(ai, appCopy.chatgptSignIn.pending);
  await page.waitForFunction((url) => (window as Window & { __opened?: string[] }).__opened?.includes(url), computerAuthUrl);
  await screenshot("M2-chatgpt-waiting", ai);
  await button(ai, common.cancel).click();
  await assertVisible(ai, copy.model.field);
  await button(ai, common.cancel).click();

  await button(section(page), copy.add).click();
  await dialog.locator("#computer-name").fill(name);
  await dialog.locator("#computer-address").fill(copy.form.addressPlaceholder);
  await dialog.locator("#computer-folder").fill(copy.form.folderPlaceholder);
  await selectKeyFile(dialog);
  for (const [state, step, code, message] of [
    ["A6-key-login", "add", "ssh_auth_failed", copy.errors.keyLogin],
    ["A6b-unreachable", "host-key", "ssh_unreachable", copy.errors.unreachable],
    ["A6c-fingerprint-changed", "host-key", "host_key_changed", copy.errors.fingerprintChanged],
    ["A7-unsupported", "add", "unsupported_computer", copy.errors.unsupported],
  ] as const) {
    fake.failNext(step, code);
    await submit.click();
    await assertVisible(dialog.locator('[data-settings-field]:has(#computer-address)'), message);
    await screenshot(state, dialog);
  }
  await button(dialog, common.cancel).click();
  const [connected, unreachable, logout] = computerFixtures;
  const signInNeeded = { ...fake.computers[0]!, model_state: "chatgpt_sign_in" as const, ai_connected: false };
  fake.computers = [{ ...connected!, model_state: "ready" }, signInNeeded, { ...unreachable! }, { ...logout! }];
  await page.reload();
  await assertVisible(row(page, connected!.name), copy.status.connected);
  await assertVisible(row(page, connected!.name), connected!.address);
  await assertVisible(row(page, signInNeeded.name), copy.status.connected);
  await assertVisible(row(page, signInNeeded.name), `${signInNeeded.address} · ${copy.modelState.chatgptSignIn}`);
  await assertVisible(row(page, unreachable!.name), copy.status.disconnected);
  await assertVisible(row(page, logout!.name), copy.status.stopsOnLogout);
  await screenshot("A2-list", section(page));
  fake.computers = computerFixtures.map((computer) => ({ ...computer }));
  await page.reload();
  const deleteDialog = page.locator('[data-test-class="computer-delete-dialog"]');
  await button(row(page, connected!.name), copy.removeComputer(connected!.name)).click();
  await screenshot("A8-delete", deleteDialog);
  await deleteDialog.getByRole("checkbox", { name: copy.removeDialog.forget }).click();
  await screenshot("A8-delete-forget", deleteDialog);
  await button(deleteDialog, common.cancel).click();
  await button(row(page, unreachable!.name), copy.removeComputer(unreachable!.name)).click();
  await deleteDialog.getByRole("checkbox", { name: copy.removeDialog.forget }).click();
  fake.failNext("delete", "computer_unreachable");
  await button(deleteDialog, copy.removeDialog.confirm).click();
  await assertVisible(deleteDialog, copy.removeDialog.unreachableTitle);
  await screenshot("A9-delete-unreachable", deleteDialog);
  return captures;
}

const server = await createNativeAppServer({
  uiRoot: resolve("packages/butler-app/client/ui/dist"), config: { user: { name: "Smoke", language } },
});
let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;
let secret = "";
let releaseStart: (() => void) | undefined;
try {
  secret = JSON.parse(readFileSync(join(server.butlerData, "app/runtime/auth/local-admin.json"), "utf8")).secret;
  const adminHeaders = { ...server.authHeaders, "x-butler-admin": secret };
  browser = await launchSmokeBrowser();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  let inventoryRevision: number | undefined;
  async function configurePage(page: Page, server: NativeAppServerHandle, adminHeaders: Record<string, string>) {
    await page.addInitScript(() => {
      const urls: string[] = [];
      Object.assign(window, { __opened: urls });
      window.open = (url) => { urls.push(String(url)); return null; };
    });
    await page.route(`${server.url}**`, async (route) => {
      const request = route.request();
      const url = new URL(request.url());
      const path = url.pathname;
      const method = request.method();
      if (path.startsWith("/computers") || (method === "GET" && path === "/credentials")) {
        await route.fulfill(await fake.respond({ method, path: path + url.search, body: request.postDataJSON() }));
        return;
      }
      const headers = { ...request.headers(), ...(path.startsWith("/security") || path === "/settings" ? adminHeaders : server.authHeaders) };
      if (path === "/memory/inventory" && method === "GET") {
        const response = await route.fetch({ headers });
        inventoryRevision = (await response.json()).data.revision;
        await route.fulfill({ response });
      } else {
        if (path.startsWith("/memory/reset/computers/")) fake.calls.push({ method, path, body: request.postDataJSON() });
        await route.continue({ headers });
      }
    });
  }
  await configurePage(page, server, adminHeaders);
  await page.goto(server.url);
  await openSettings(page);

  await button(page, appCopy.settings.sections.devices).click();
  assert.equal(await page.getByRole("switch", { name: appCopy.settings.security.remoteAccess, exact: true }).getAttribute("aria-checked"), "false");
  await button(page, appCopy.settings.sections.computers).click();
  // A1 and required fields.
  await assertVisible(section(page), copy.empty);
  assert(await button(section(page), copy.add).isVisible());
  await button(section(page), copy.add).click();
  const dialog = addDialog(page);
  const submit = button(dialog, copy.form.submit).and(dialog.locator('button[type="submit"]'));
  assert(await submit.isDisabled());
  await submit.hover({ force: true });
  await assertVisible(page.getByRole("tooltip"), copy.form.required);
  await assertVisible(dialog.getByRole("combobox").first(), copy.model.options.follow);
  const name = copy.form.namePlaceholder;
  const address = copy.form.addressPlaceholder;
  const folder = copy.form.folderPlaceholder;
  const keyFile = copy.form.keyFilePlaceholder;
  await dialog.locator("#computer-name").fill(name);
  await dialog.locator("#computer-address").fill(address);
  await dialog.locator("#computer-folder").fill("~");
  await selectKeyFile(dialog);
  await submit.click();
  await assertVisible(dialog, copy.errors.homeFolder);
  assert.equal(await page.evaluate(() => document.activeElement?.id), "computer-folder");
  assert.equal(lastCall("POST", "/computers/host-key"), undefined);
  // A5
  await dialog.locator("#computer-folder").fill(folder);
  await dialog.locator("#computer-port").fill("22");
  await dialog.locator("#computer-key-file").fill(keyFile);
  await variables(dialog).fill(environmentText);
  fake.holds.start = new Promise<void>((resolve) => { releaseStart = resolve; });
  const startRequest = page.waitForRequest((request) => /^\/computers\/[^/]+\/start$/u.test(new URL(request.url()).pathname));
  await submit.click();
  await startRequest;
  assert.equal(await page.getByRole("alertdialog").count(), 0);
  assert.deepEqual(lastCall("POST", "/computers/host-key")?.body, { address, port: 22, key_file: keyFile });
  assert.deepEqual(lastCall("POST", "/computers")?.body, {
    name, address, port: 22, key_file: keyFile, folder, model_source: "follow", environment: [], environment_text: environmentText,
  });
  await assertVisible(dialog.locator('[data-slot="dialog-footer"]').getByRole("status"), copy.form.progress.starting);
  assert.equal(await dialog.locator("input:disabled").count(), 5);
  assert.equal(await button(dialog, common.close).count(), 0);
  assert(await button(dialog, common.cancel).isDisabled());
  releaseStart?.();
  await dialog.waitFor({ state: "hidden" });
  await button(setupDialog(page), copy.setup.none).click();
  await setupDialog(page).waitFor({ state: "hidden" });
  assert.equal(await aiDialog(page).count(), 0);
  await row(page, name).waitFor();
  await assertVisible(row(page, name), copy.status.connected);
  // E2, M2 and E3.
  const computerPath = `/computers/${fake.computers[0]!.id}`;
  await button(row(page, name), copy.edit).click();
  await assertVisible(dialog, copy.form.editTitle);
  for (const [field, value] of [
    ["name", name], ["address", address], ["port", "22"], ["key-file", keyFile], ["folder", folder],
  ]) {
    assert.equal(await dialog.locator(`#computer-${field}`).inputValue(), value);
  }
  await assertVisible(dialog.getByRole("combobox").first(), copy.model.options.follow);
  assert.equal(await variables(dialog).inputValue(), environmentText);
  assert.equal(await dialog.getByPlaceholder(copy.form.environment.saved).inputValue(), "");
  const editedName = `${name} 2`;
  await dialog.locator("#computer-name").fill(editedName);
  const save = button(dialog, copy.form.save);
  for (const [line, message, field] of [
    [2, copy.errors.environment.lineReserved(2), "#computer-environment-text"],
    [undefined, copy.errors.environment.reserved, "#computer-environment"],
  ] as const) {
    fake.failNext("edit", "computer_env_name_reserved", line);
    await save.click();
    await assertVisible(dialog, message);
    assert.equal(await dialog.locator(field).evaluate((node) => node === document.activeElement), true);
  }
  await save.click();
  await dialog.waitFor({ state: "hidden" });
  assert.deepEqual(lastCall("PUT", computerPath)?.body, {
    name: editedName, address, port: 22, key_file: keyFile, folder, model_source: "follow", default_model: fake.models[0]!.model_ref, environment: [{ name: "API_TOKEN" }], environment_text: environmentText,
  });

  await button(row(page, editedName), copy.edit).click();
  await dialog.getByRole("combobox").first().click();
  await page.getByRole("option", { name: copy.model.options.chatgpt, exact: true }).click();
  await save.click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal((lastCall("PUT", computerPath)?.body as { model_source?: string } | undefined)?.model_source, "chatgpt");
  const ai = aiDialog(page);
  await button(ai, appCopy.chatgptPlan.continue).click();
  await assertVisible(ai, appCopy.chatgptSignIn.pending);
  await page.waitForFunction((url) => (window as Window & { __opened?: string[] }).__opened?.includes(url), computerAuthUrl);
  assert.deepEqual(lastCall("POST", `${computerPath}/oauth/start`)?.body, { kind: "default" });
  assert.equal(await ai.getByText(copy.model.field, { exact: true }).count(), 0);
  const cancelled = page.waitForResponse((response) => new URL(response.url()).pathname === `${computerPath}/oauth/flow_1/cancel` && response.request().method() === "POST");
  await button(ai, common.cancel).click();
  assert.equal((await cancelled).status(), 200);
  await assertVisible(ai, copy.model.field);
  await button(ai, common.cancel).click();
  await ai.waitFor({ state: "hidden" });
  await button(row(page, editedName), copy.edit).click();
  fake.failNext("edit", "computer_host_different");
  await save.click();
  await assertVisible(dialog.locator('[data-settings-field]:has(#computer-address)'), copy.errors.otherComputer);
  await button(dialog, common.cancel).click();
  // A6, A6b, A6c and A7.
  await button(section(page), copy.add).click();
  await dialog.locator("#computer-name").fill(name);
  await dialog.locator("#computer-address").fill(address);
  await dialog.locator("#computer-folder").fill(folder);
  await selectKeyFile(dialog);
  for (const [step, code, message] of [
    ["add", "ssh_auth_failed", copy.errors.keyLogin],
    ["host-key", "ssh_unreachable", copy.errors.unreachable],
    ["host-key", "host_key_changed", copy.errors.fingerprintChanged],
    ["add", "unsupported_computer", copy.errors.unsupported],
  ] as const) {
    fake.failNext(step, code);
    await submit.click();
    await assertVisible(dialog.locator('[data-settings-field]:has(#computer-address)'), message);
    assert.equal(await dialog.locator("input:enabled").count(), 5);
    assert.equal(await page.evaluate(() => document.activeElement?.id), "computer-address");
  }
  await button(dialog, common.cancel).click();
  // A2 and A10.
  fake.computers = computerFixtures.map((computer) => ({ ...computer }));
  fake.mainModel = "chatgpt";
  await page.reload();
  await openSettings(page);
  const [connected, unreachable, logout] = computerFixtures;
  await assertVisible(row(page, connected!.name), copy.status.connected);
  await button(section(page), copy.add).click();
  await assertVisible(dialog.getByRole("combobox").first(), copy.model.options.chatgpt);
  await button(dialog, common.cancel).click();
  fake.mainModel = "key";
  await assertVisible(row(page, unreachable!.name), copy.status.disconnected);
  await assertVisible(row(page, logout!.name), copy.status.stopsOnLogout);
  await row(page, logout!.name).hover();
  await assertVisible(page.getByRole("tooltip"), copy.stopsOnLogoutHint);
  // A8, then the same action with the memory option checked.
  const removal = copy.removeDialog;
  const deleteDialog = page.locator('[data-test-class="computer-delete-dialog"]');
  const forget = deleteDialog.getByRole("checkbox", { name: removal.forget });
  await button(row(page, connected!.name), copy.removeComputer(connected!.name)).click();
  await assertVisible(deleteDialog, removal.title);
  await assertVisible(deleteDialog, removal.body);
  assert.equal(await forget.getAttribute("aria-checked"), "false");
  await button(deleteDialog, removal.confirm).click();
  await row(page, connected!.name).waitFor({ state: "hidden" });
  assert.equal(fake.calls.filter(({ method, path }) => method === "DELETE" && path === `/computers/${connected!.id}`).length, 1);
  assert(!fake.calls.some(({ path }) => path.startsWith("/memory/reset/computers/")));
  const resetPath = `/memory/reset/computers/${unreachable!.id}`;
  await button(row(page, unreachable!.name), copy.removeComputer(unreachable!.name)).click();
  await forget.click();
  assert.equal(await forget.getAttribute("aria-checked"), "true");
  fake.failNext("delete", "computer_unreachable");
  await button(deleteDialog, removal.confirm).click();
  await assertVisible(deleteDialog, removal.unreachableTitle);
  await assertVisible(deleteDialog, removal.unreachableBody);
  assert.equal(await forget.count(), 0);
  assert(!fake.calls.some(({ path }) => path === resetPath));
  const reset = page.waitForResponse((response) => new URL(response.url()).pathname === resetPath);
  await button(deleteDialog, removal.forceConfirm).click();
  assert.equal((await reset).status(), 202);
  const deleted = fake.calls.findIndex(({ method, path }) => method === "DELETE" && path === `/computers/${unreachable!.id}?force=true`);
  const resetCall = fake.calls.findIndex(({ method, path }) => method === "POST" && path === resetPath);
  assert(deleted >= 0 && resetCall > deleted);
  const resetBody = fake.calls[resetCall]!.body as { operation_id: string; inventory_revision: number };
  assert.match(resetBody.operation_id, /^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/u);
  assert.equal(typeof inventoryRevision, "number");
  assert.equal(resetBody.inventory_revision, inventoryRevision);
  await row(page, unreachable!.name).waitFor({ state: "hidden" });
  await verifyLayouts(page);
  assert.equal(server.stubModelCalls.length, 0);
  console.log(JSON.stringify({
    ok: true, checks: ["empty", "required", "home-folder", "starting", "model-default", "chatgpt", "edit", "failures", "statuses", "delete", "delete-unreachable", "forget-memories", "layouts"], widths,
  }));
  const eventPage = await browser.newPage({ viewport: { width: 1280, height: 1000 } });
  try {
    await server.signIn(eventPage);
    await configurePage(eventPage, server, adminHeaders);
    await checkComputerSignInEvent(eventPage, {
      fake,
      async serve(events) {
        let sent = 0;
        await eventPage.route("**/events/live**", async route => {
          const event = events[sent++];
          if (!event) return route.fulfill({ status: 204 });
          await route.fulfill({ contentType: "text/event-stream", body: `data: ${JSON.stringify(await event)}\n\n` });
        });
        await eventPage.goto(server.url);
      },
    });
    console.log("Computers sign-in event checks passed");
  } finally {
    await eventPage.close();
  }
  await captureRemovedComputer(browser, language);
  const screenshots = process.env.BUTLER_SMOKE_SCREENSHOTS;
  if (screenshots !== undefined) {
    const output = resolve(screenshots);
    mkdirSync(output, { recursive: true });
    await page.close();
    let captures = 0;
    for (const [locale, variants] of captureCells([
      ["ko", captureCells([["light", "desktop", 1280, 1200], ["dark", "desktop", 1280, 1200], ["light", "mobile", 375, 1280], ["dark", "mobile", 375, 1280]] as const)],
      ["en", captureCells([["light", "desktop", 1280, 1200], ["light", "mobile", 375, 1280]] as const)],
    ] as const)) {
      setAppCopyLanguage(locale);
      const captureServer = await createNativeAppServer({
        uiRoot: resolve("packages/butler-app/client/ui/dist"), config: { user: { name: "Smoke", language: locale } },
      });
      let captureSecret = "";
      try {
        captureSecret = JSON.parse(readFileSync(join(captureServer.butlerData, "app/runtime/auth/local-admin.json"), "utf8")).secret;
        const headers = { ...captureServer.authHeaders, "x-butler-admin": captureSecret };
        for (const [theme, size, width, height] of variants) {
          fake.computers = [];
          await captureServer.api("/settings", { method: "PATCH", headers, body: JSON.stringify({ appearance_theme: theme }) });
          const context = await browser.newContext({ deviceScaleFactor: 2, viewport: { width, height } });
          try {
            const capturePage = await context.newPage();
            await captureServer.signIn(capturePage);
            await configurePage(capturePage, captureServer, headers);
            await capturePage.goto(`${captureServer.url}?settings=computers`, { waitUntil: "domcontentloaded" });
            captures += await captureStates(capturePage, output, `${locale}-${theme}-${size}`);
          } finally {
            await context.close();
          }
        }
      } catch (error) {
        const message = String(error).replaceAll(captureServer.token, "[redacted]");
        throw new Error(captureSecret ? message.replaceAll(captureSecret, "[redacted]") : message, { cause: error });
      } finally {
        await captureServer.stop();
      }
    }
    console.log(JSON.stringify({ captures }));
  }
} catch (error) {
  const message = String(error).replaceAll(server.token, "[redacted]");
  console.error(secret ? message.replaceAll(secret, "[redacted]") : message);
  process.exitCode = 1;
} finally {
  releaseStart?.();
  try { await browser?.close(); } finally { await server.stop(); }
}
