import { strict as assert } from "node:assert";
import { join } from "node:path";
import type { Locator, Page } from "playwright";
import { appCopy } from "../../packages/butler-app/client/ui/src/app/copy.ts";
import { computerAuthUrl, computerFixtures, type createComputersFake } from "./computers-fixtures.ts";
import { smokeCapture } from "./smoke-capture.ts";

export const address = "user@192.0.2.12";
export const environmentText = "APP_MODE=development\nLOG_LEVEL=info";
export const variables = (dialog: Locator) => dialog.locator("#computer-environment-text");
export const section = (page: Page) => page.locator('[data-settings-section-id="computers"]');
export const button = (scope: Page | Locator, name: string) => scope.getByRole("button", { name, exact: true });
export const addDialog = (page: Page) => page.locator('[data-test-class="computer-add-dialog"]');
export const selectKeyFile = (dialog: Locator) => dialog.getByRole("radio", { name: appCopy.computers.form.authKeyFile, exact: true }).click();
export const addFlow = (page: Page) => page.locator('[data-test-class="computer-add-flow"]');
export const aiDialog = (page: Page) => page.locator('[data-test-class="computer-ai-dialog"]');
export const row = (page: Page, name: string) => section(page).locator('[data-test-class="computer-row"]')
  .filter({ has: page.getByText(name, { exact: true }) });

export async function assertVisible(scope: Page | Locator, text: string) {
  const item = scope.getByText(text, { exact: true });
  await item.waitFor();
  assert(await item.isVisible(), text);
}

export async function captureStates(page: Page, fake: ReturnType<typeof createComputersFake>, output: string, variant: string) {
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
  const flow = addFlow(page);
  const next = button(flow, copy.flow.next);
  const submit = button(flow, copy.form.submit);
  assert.equal(await variables(flow).count(), 0);
  await screenshot("F1-connect", flow);

  const name = copy.form.namePlaceholder;
  const secondName = `${name} 2`;
  const steps = [
    ["host-key", "F3a-checking", copy.form.progress.checking],
    ["add", "F3b-registering", copy.form.progress.registering],
    ["start", "F3c-starting", copy.form.progress.starting],
  ] as const;
  const fillConnection = async (computerName: string) => {
    await flow.locator("#computer-name").fill(computerName);
    await flow.locator("#computer-address").fill(address);
    await selectKeyFile(flow);
    await flow.locator("#computer-key-file").fill(copy.form.keyFilePlaceholder);
  };
  await fillConnection(name);
  await screenshot("F1b-connect-key-file", flow);
  await next.click();
  await flow.locator("#computer-folder").fill(copy.form.folderPlaceholder);
  await screenshot("F2-folder", flow);
  const holds = steps.map(() => Promise.withResolvers<void>());
  fake.holds = Object.fromEntries(steps.map(([step], index) => [step, holds[index]!.promise]));
  fake.nextModelState = "chatgpt_sign_in";
  try {
    await submit.click();
    for (const [index, [, state, label]] of steps.entries()) {
      await assertVisible(flow.getByRole("listitem").and(flow.locator('[aria-current="step"]')), label);
      await screenshot(state, flow);
      holds[index]!.resolve();
    }
    await assertVisible(flow, copy.setup.chatgptTitle);
    await screenshot("F4-chatgpt", flow);
    await button(flow, copy.setup.signIn).click();
    await assertVisible(flow, appCopy.chatgptSignIn.pending);
    await screenshot("F4b-chatgpt-waiting", flow);
    fake.oauthStatus = "completed";
    await assertVisible(flow, copy.setup.modelTitle);
    await flow.getByRole("combobox", { name: copy.setup.modelField }).click();
    await page.getByRole("option", { name: "GPT-5.5 (ChatGPT)", exact: true }).click();
    await screenshot("F5-model", flow);
    await button(flow, copy.setup.save).click();
    await flow.waitFor({ state: "hidden" });
  } finally {
    for (const hold of holds) hold.resolve();
    fake.holds = {};
    fake.nextModelState = "ready";
    fake.oauthStatus = "pending";
  }

  const models = fake.models;
  try {
    for (const [computerName, state, available] of [
      [secondName, "F5b-model-api-keys", models],
      [`${name} 3`, "F5c-model-none-available", []],
    ] as const) {
      fake.models = [...available];
      fake.nextModelState = available.length ? "ready" : "needed";
      await button(section(page), copy.add).click();
      await fillConnection(computerName);
      await next.click();
      await flow.locator("#computer-folder").fill(copy.form.folderPlaceholder);
      await submit.click();
      await assertVisible(flow, copy.setup.modelTitle);
      if (!available.length) assert(await button(flow, copy.setup.save).isDisabled());
      await screenshot(state, flow);
      await button(flow, copy.setup.none).click();
      await flow.waitFor({ state: "hidden" });
    }
  } finally {
    fake.models = models;
    fake.nextModelState = "ready";
  }

  await button(row(page, secondName), copy.edit).click();
  await assertVisible(dialog, copy.form.editTitle);
  const environment = copy.form.environment;
  await dialog.locator("#computer-port").fill("22");
  await variables(dialog).fill(environmentText);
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
  await fillConnection(name);
  for (const [state, step, code, message] of [
    ["A6-key-login", "add", "ssh_auth_failed", copy.errors.keyLogin],
    ["A6b-unreachable", "host-key", "ssh_unreachable", copy.errors.unreachable],
    ["A6c-fingerprint-changed", "host-key", "host_key_changed", copy.errors.fingerprintChanged],
    ["A7-unsupported", "add", "unsupported_computer", copy.errors.unsupported],
  ] as const) {
    fake.failNext(step, code);
    await next.click();
    await flow.locator("#computer-folder").fill(copy.form.folderPlaceholder);
    await submit.click();
    await assertVisible(flow.locator('[data-settings-field]:has(#computer-address)'), message);
    await screenshot(state, flow);
  }
  await button(flow, common.cancel).click();

  const [connected, unreachable, logout] = computerFixtures;
  const signInNeeded = { ...fake.computers[1]!, model_state: "chatgpt_sign_in" as const, ai_connected: false };
  fake.computers = [{ ...connected!, model_state: "ready" }, signInNeeded, { ...unreachable! }, { ...logout! }];
  await page.reload();
  await assertVisible(row(page, connected!.name), copy.status.connected);
  await assertVisible(row(page, connected!.name), connected!.address);
  await assertVisible(row(page, signInNeeded.name), copy.status.connected);
  await assertVisible(row(page, signInNeeded.name), `${signInNeeded.address} · ${copy.modelState.chatgptSignIn}`);
  await assertVisible(row(page, unreachable!.name), copy.status.disconnected);
  await assertVisible(row(page, logout!.name), copy.status.connected);
  await assertVisible(row(page, logout!.name), `${logout!.address} · ${copy.stopsOnLogout}`);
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
