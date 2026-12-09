import { captureCells } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Page } from "playwright";
import { appCopy, setAppCopyLanguage } from "../../packages/butler-app/client/ui/src/app/copy.ts";
import {
  addDialog, addFlow, address, aiDialog, assertVisible, button, captureStates, environmentText, row, section, selectKeyFile, variables,
} from "../support/computers-capture.ts";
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
const lastCall = (method: string, path: string) => fake.calls.findLast((call) => call.method === method && call.path === path);

async function openSettings(page: Page) {
  await button(page, appCopy.sidebar.settings).click();
  await button(page, appCopy.settings.sections.computers).click();
}

async function verifyLayouts(page: Page) {
  await button(section(page), copy.add).click();
  for (const width of widths) {
    await page.setViewportSize({ width, height: 900 });
    for (const area of [section(page), addFlow(page)]) {
      const fits = await area.evaluate((node) => node.scrollWidth <= node.clientWidth + 1);
      assert(fits, `Computers UI fits ${width}px`);
    }
  }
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
  const flow = addFlow(page);
  const next = button(flow, copy.flow.next);
  const submit = button(flow, copy.form.submit);
  assert(await next.isDisabled());
  await next.hover({ force: true });
  await assertVisible(page.getByRole("tooltip"), copy.form.required);
  assert.equal(await flow.getByRole("combobox").count(), 0);

  const name = copy.form.namePlaceholder;
  const folder = copy.form.folderPlaceholder;
  const keyFile = copy.form.keyFilePlaceholder;
  await flow.locator("#computer-name").fill(name);
  await flow.locator("#computer-address").fill(address);
  await selectKeyFile(flow);
  await flow.locator("#computer-key-file").fill(keyFile);
  await next.click();
  await flow.locator("#computer-folder").fill("~");
  await submit.click();
  await assertVisible(flow, copy.errors.homeFolder);
  assert.equal(await page.evaluate(() => document.activeElement?.id), "computer-folder");
  assert.equal(lastCall("POST", "/computers/host-key"), undefined);

  await flow.locator("#computer-folder").fill(folder);
  fake.holds.start = new Promise<void>((resolve) => { releaseStart = resolve; });
  const startRequest = page.waitForRequest((request) => /^\/computers\/[^/]+\/start$/u.test(new URL(request.url()).pathname));
  await submit.click();
  await startRequest;
  assert.equal(await page.getByRole("alertdialog").count(), 0);
  assert.deepEqual(lastCall("POST", "/computers/host-key")?.body, { address, key_file: keyFile });
  assert.deepEqual(lastCall("POST", "/computers")?.body, {
    name, address, key_file: keyFile, folder, model_source: "follow", environment: [], environment_text: "",
  });
  await assertVisible(flow.getByRole("listitem").and(flow.locator('[aria-current="step"]')), copy.form.progress.starting);
  assert.equal(await flow.locator("input").count(), 0);
  assert.equal(await button(flow, common.close).count(), 0);
  assert.equal(await button(flow, common.cancel).count(), 0);
  releaseStart?.();
  await button(flow, copy.setup.none).click();
  await flow.waitFor({ state: "hidden" });
  assert.equal(await aiDialog(page).count(), 0);
  await row(page, name).waitFor();
  await assertVisible(row(page, name), copy.status.connected);

  // E2, M2 and E3.
  const computerPath = `/computers/${fake.computers[0]!.id}`;
  await button(row(page, name), copy.edit).click();
  await assertVisible(dialog, copy.form.editTitle);
  for (const [field, value] of [
    ["name", name], ["address", address], ["port", ""], ["key-file", keyFile], ["folder", folder],
  ]) {
    assert.equal(await dialog.locator(`#computer-${field}`).inputValue(), value);
  }
  await assertVisible(dialog.getByRole("combobox").first(), copy.model.options.follow);
  await variables(dialog).fill(environmentText);
  assert.equal(await variables(dialog).inputValue(), environmentText);
  assert.equal(await dialog.getByPlaceholder(copy.form.environment.saved).inputValue(), "");
  await dialog.locator("#computer-port").fill("22");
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
    name: editedName, address, port: 22, key_file: keyFile, folder, model_source: "follow", environment: [{ name: "API_TOKEN" }], environment_text: environmentText,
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
  await flow.locator("#computer-name").fill(name);
  await flow.locator("#computer-address").fill(address);
  await selectKeyFile(flow);
  for (const [step, code, message] of [
    ["add", "ssh_auth_failed", copy.errors.keyLogin],
    ["host-key", "ssh_unreachable", copy.errors.unreachable],
    ["host-key", "host_key_changed", copy.errors.fingerprintChanged],
    ["add", "unsupported_computer", copy.errors.unsupported],
  ] as const) {
    fake.failNext(step, code);
    await next.click();
    await flow.locator("#computer-folder").fill(folder);
    await submit.click();
    await assertVisible(flow.locator('[data-settings-field]:has(#computer-address)'), message);
    assert.equal(await flow.locator("input:enabled").count(), 3);
    assert.equal(await page.evaluate(() => document.activeElement?.id), "computer-address");
  }
  await button(flow, common.cancel).click();

  // A2 and A10.
  fake.computers = computerFixtures.map((computer) => ({ ...computer }));
  fake.mainModel = "chatgpt";
  await page.reload();
  await openSettings(page);
  const [connected, unreachable, logout] = computerFixtures;
  await assertVisible(row(page, connected!.name), copy.status.connected);
  await button(section(page), copy.add).click();
  assert.equal(await flow.getByRole("combobox").count(), 0);
  await button(flow, common.cancel).click();
  fake.mainModel = "key";
  await assertVisible(row(page, unreachable!.name), copy.status.disconnected);
  await assertVisible(row(page, logout!.name), copy.status.connected);
  await assertVisible(row(page, logout!.name), `${logout!.address} · ${copy.stopsOnLogout}`);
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
            captures += await captureStates(capturePage, fake, output, `${locale}-${theme}-${size}`);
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
