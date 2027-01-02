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
const newestText = "Loam and clay retain different amounts of water.";
const reference = { id: "soil-reference", kind: "bookmark", title: "Soil reference", url: "https://soil.example/", capturedAt: new Date().toISOString() };
const server = await createNativeAppServer({
  uiRoot: resolve("packages/butler-app/client/ui/dist"),
  config: { user: { name: "Smoke", language: "en" } },
  stubReply: async (call) => {
    const input = JSON.stringify(call.messages.at(-1));
    if (input.includes("Hold this turn.")) {
      started.resolve();
      await held.promise;
      return "Done.";
    }
    if (input.includes("Compare these soils.")) return newestText;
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
  await server.api("/library", { method: "POST", body: JSON.stringify(reference) });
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

  const bar = page.getByRole("toolbar", { name: copy.quotes.selectedText });
  const chrome = page.locator('[data-test-class="titlebar-title"]');
  const selectIntroduction = () => introduction.click({ clickCount: 3, delay: 50 });
  const copySelection = bar.getByRole("button", { name: appCopy.common.copy, exact: true });
  const quoteSelection = bar.getByRole("button", { name: copy.quotes.quote, exact: true });
  await selectIntroduction();
  await copySelection.click();
  await chrome.click();
  await bar.waitFor({ state: "hidden" });

  await selectIntroduction();
  await introduction.click({ button: "right" });
  await menu.getByRole("menuitem", { name: copy.quotes.quote, exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await chrome.click();
  await bar.waitFor({ state: "hidden" });

  await selectIntroduction();
  await quoteSelection.click();
  const draft = page.locator('[data-slot="composer-expanded-body"]');
  const draftQuotes = draft.locator('[data-slot="quoted-passage"]');
  await draftQuotes.getByText(paragraph, { exact: true }).waitFor();
  // Quoting focuses the composer on the next frame, which replaces the page's selection.
  await page.waitForFunction(() => {
    const editor = document.querySelector('[data-slot="composer-expanded-body"] [contenteditable="true"]');
    return editor !== null && editor === document.activeElement && editor.contains(window.getSelection()!.anchorNode);
  });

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

  await page.locator('[data-test-class="library-entry"]').click();
  await page.locator("[data-library-item]").filter({ hasText: reference.title }).getByRole("button", { name: appCopy.browser.more }).click();
  await page.getByRole("menuitem", { name: appCopy.browser.attach, exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: appCopy.lists.butler, exact: true }).click();
  const attachment = draft.locator('[data-slot="attachment-item"]').filter({ hasText: reference.title });
  await attachment.waitFor();

  await page.reload();
  const editable = page.locator('[contenteditable="true"]');
  await attachment.waitFor();
  await draftQuotes.getByText(tableText.replace("\t", " "), { exact: true }).waitFor();
  assert.equal(await draftQuotes.count(), 1);
  await attachment.getByRole("button", { name: appCopy.browser.remove }).click();
  await editable.fill("Compare these soils.");
  const sent = page.waitForRequest(request => request.method() === "POST" && new URL(request.url()).pathname === "/messages");
  await editable.press("Control+Enter");
  assert.deepEqual((await sent).postDataJSON().content_parts.quotes, [sessionQuote(tableText)]);
  const bubble = page.locator('[data-test-class~="message"][data-test-class~="user"]').filter({ hasText: "Compare these soils." });
  const newest = page.getByText(newestText, { exact: true });
  await newest.waitFor();

  await page.addInitScript(() => localStorage.removeItem("butler:message-cache:v1:general"));
  await page.route("**/session-view?**", async route => {
    const response = await route.fetch({ headers: { ...route.request().headers(), origin: new URL(server.url).origin } });
    const json = await response.json();
    json.data.messages = json.data.messages.filter((message: { id: string }) => message.id !== source);
    await route.fulfill({ response, json });
  });
  await page.route("**/events/live**", route => route.abort());
  await page.reload();
  await newest.waitFor();
  assert.equal(await introduction.count(), 0);
  const live = page.waitForResponse(response => new URL(response.url()).pathname === "/events/live" && response.ok());
  await page.unrouteAll();
  await live;
  const sourcePage = page.waitForResponse(response => new URL(response.url()).pathname === "/space/branch-source" && response.ok());
  await bubble.locator('[data-slot="quoted-passage"]').getByRole("button", { name: tableText.replace("\t", " "), exact: true }).click();
  await sourcePage;
  await page.waitForFunction(id => {
    const target = document.querySelector(`section[data-quote-source="${CSS.escape(id)}"]`);
    const bounds = target?.getBoundingClientRect();
    return bounds && bounds.top < window.innerHeight && bounds.bottom > 0;
  }, source);
  assert.equal(await newest.count(), 0);
  await page.getByRole("button", { name: copy.scrollToBottom.ariaLabel }).click();
  await newest.waitFor();
  assert.ok(await newest.evaluate(element => {
    const bounds = element.getBoundingClientRect();
    return bounds.top < window.innerHeight && bounds.bottom > 0;
  }));

  await editable.fill("Hold this turn.");
  await editable.press("Control+Enter");
  await started.promise;
  await newest.click({ clickCount: 3, delay: 50 });
  await quoteSelection.click();
  await editable.fill("A queued reply.");
  await editable.press("Control+Enter");
  const queued = page.locator('[data-test-class="queued-message"]').filter({ hasText: "A queued reply." });
  await queued.locator('[data-slot="quoted-passage"]').getByText(newestText, { exact: true }).waitFor();
  await queued.getByRole("button", { name: appCopy.composer.editQueuedMessage }).click();
  await draftQuotes.getByText(newestText, { exact: true }).waitFor();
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
