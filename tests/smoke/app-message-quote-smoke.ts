import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { appCopy } from "../../packages/butler-app/client/ui/src/app/copy.ts";
import type { MessageQuote } from "../../packages/butler-app/client/ui/src/app/messageContent.ts";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";

const held = Promise.withResolvers<void>();
const started = Promise.withResolvers<void>();
const paragraph = "A passage to quote.";
const tableText = "Loam\tClay";
const server = await createNativeAppServer({
  uiRoot: resolve("packages/butler-app/client/ui/dist"),
  config: { user: { name: "Smoke", language: "en" } },
  stubReply: async (call) => {
    if (JSON.stringify(call.messages.at(-1)).includes("Hold this turn.")) {
      started.resolve();
      await held.promise;
    }
    return paragraph + "\n\n| First | Second |\n| --- | --- |\n| Loam | Clay |";
  },
});
let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;

try {
  browser = await launchSmokeBrowser();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await server.signIn(page);
  await page.addInitScript(() => localStorage.setItem("butler:app-ui-state:v1", JSON.stringify({
    schema: "butler.app-ui-state.v1", cached_at: new Date().toISOString(), active_session_id: "general",
  })));
  await server.api("/messages", {
    method: "POST",
    body: JSON.stringify({ chat_id: "general", text: "Show two types of soil." }),
  });
  await page.goto(server.url);
  const copy = appCopy.conversation;
  const answer = page.locator('section[data-quote-source]').first();
  const introduction = answer.getByText(paragraph, { exact: true });
  await introduction.waitFor();
  const source = await answer.getAttribute("data-quote-source");
  assert(source);
  const sessionQuote = (text: string): MessageQuote => ({ source: { kind: "message", message_id: source }, text });
  const menu = page.getByRole("menu");
  const menuItems = menu.getByRole("menuitem");
  const branches = [appCopy.interfaceStatus.branchChat, appCopy.interfaceStatus.branchProject];
  await introduction.click({ button: "right" });
  await menu.waitFor();
  assert.deepEqual(await menuItems.allTextContents(), [copy.messageActions.copyMessage, ...branches]);
  await page.keyboard.press("Escape");

  await introduction.evaluate(element => {
    const selection = window.getSelection()!;
    selection.selectAllChildren(element);
    element.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, button: 0 }));
  });
  const bar = page.getByRole("toolbar", { name: copy.quotes.selectedText });
  await bar.getByRole("button", { name: appCopy.common.copy, exact: true }).waitFor();
  await bar.getByRole("button", { name: copy.quotes.quote, exact: true }).click();
  const draft = page.locator('[data-slot="composer-expanded-body"]');
  const draftQuotes = draft.locator('[data-slot="quoted-passage"]');
  await draftQuotes.getByText(paragraph, { exact: true }).waitFor();

  const loam = answer.getByRole("cell", { name: "Loam" });
  await loam.evaluate(cell => {
    const range = document.createRange();
    range.setStart(cell, 0);
    const next = cell.nextElementSibling!;
    range.setEnd(next, next.childNodes.length);
    const selection = window.getSelection()!;
    selection.removeAllRanges();
    selection.addRange(range);
  });
  await loam.dispatchEvent("contextmenu", { button: 2 });
  await menu.waitFor();
  assert.deepEqual(await menuItems.allTextContents(), [copy.quotes.quote, appCopy.common.copy, copy.messageActions.copyMessage, ...branches]);
  await menu.getByRole("menuitem", { name: copy.quotes.quote, exact: true }).click();
  await draftQuotes.nth(1).waitFor();
  await draftQuotes.first().getByRole("button", { name: copy.quotes.remove }).click();

  await page.reload();
  const editable = page.locator('[contenteditable="true"]');
  const compact = page.locator('[data-slot="composer-compact-preview"]');
  await editable.or(compact).first().waitFor();
  if (await compact.isVisible()) await compact.click();
  await draftQuotes.first().waitFor();
  assert.equal(await draftQuotes.count(), 1);
  await editable.fill("Compare these soils.");
  const sent = page.waitForRequest(request => request.method() === "POST" && new URL(request.url()).pathname === "/messages");
  await editable.press("Control+Enter");
  assert.deepEqual((await sent).postDataJSON().content_parts.quotes, [sessionQuote(tableText)]);
  const bubble = page.locator('[data-test-class~="message"][data-test-class~="user"]').filter({ hasText: "Compare these soils." });
  await bubble.locator('[data-slot="quoted-passage"]').waitFor();
  await bubble.getByRole("button", { name: copy.quotes.openSource }).click();
  await page.waitForFunction(id => {
    const target = document.querySelector(`section[data-quote-source="${CSS.escape(id)}"]`);
    const bounds = target?.getBoundingClientRect();
    return bounds && bounds.top < window.innerHeight && bounds.bottom > 0;
  }, source);
  await page.locator('section[data-quote-source]').nth(1).waitFor();

  await editable.fill("Hold this turn.");
  await editable.press("Control+Enter");
  await started.promise;
  await introduction.evaluate(element => {
    window.getSelection()!.selectAllChildren(element);
    element.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, button: 0 }));
  });
  await bar.getByRole("button", { name: copy.quotes.quote, exact: true }).click();
  await editable.fill("A queued reply.");
  await editable.press("Control+Enter");
  const queued = page.locator('[data-test-class="queued-message"]').filter({ hasText: "A queued reply." });
  await queued.locator('[data-slot="quoted-passage"]').getByText(paragraph, { exact: true }).waitFor();
  await queued.getByRole("button", { name: appCopy.composer.editQueuedMessage }).click();
  await draftQuotes.getByText(paragraph, { exact: true }).waitFor();
  assert.equal(await editable.innerText(), "A queued reply.");

  console.log(JSON.stringify({ ok: true, service: "butler-app-message-quote-smoke" }));
} finally {
  held.resolve();
  try {
    await browser?.close();
  } finally {
    await server.stop();
  }
}
