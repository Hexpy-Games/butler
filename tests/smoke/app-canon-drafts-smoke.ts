// New task dialog: typing in the Markdown editor with real key events (Korean through Chromium IME input) and its drafts,
// and the description of an existing task.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import type { CDPSession, Locator, Page } from "playwright";
import { createNativeAppServer, type NativeAppServerHandle } from "../support/native-app-server.ts";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";
import { openCanonBoard, seedCanonBoard, waitToast } from "../support/canon-board-scenarios.ts";
import { selectBoardPlan } from "../support/canon-board-selector.ts";
import { closeCanonAside } from "../support/canon-board-aside.ts";
import { assertFocused } from "../support/canon-inline-edit-flows.ts";
import { chromiumIme, hangulKeys } from "../support/hangul-ime.ts";
import type { EpicDetail, EpicDraft } from "../../packages/butler-protocol/src/canon-contracts.ts";

const dialogOf = (page: Page) => page.getByRole("dialog", { name: "새 과제", exact: true });
const editorOf = (page: Page) => dialogOf(page).getByRole("textbox", { name: "설명", exact: true });
const titleOf = (page: Page) => dialogOf(page).getByLabel("제목", { exact: true });
const slashMenu = (page: Page) => page.getByRole("listbox", { name: "블록", exact: true });
const nextFrames = (page: Page) => page.evaluate(() => new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
const lineEnd = process.platform === "darwin" ? "Meta+ArrowRight" : "End";

/** Tag and text of each block of the editor. */
const blocks = (page: Page) => editorOf(page).evaluate(root => [...root.children].map(block => [block.tagName, block.textContent ?? ""]));

const listDrafts = async (server: NativeAppServerHandle, projectId: string) =>
  (await server.api<{ drafts: EpicDraft[] }>(`/projects/${projectId}/canon/drafts`)).drafts;
const savedAs = (page: Page, title: string, description: string) => page.waitForResponse(response => {
  if (response.request().method() !== "POST" || !new URL(response.url()).pathname.endsWith("/canon/drafts")) return false;
  const body = response.request().postDataJSON().body;
  return body.title === title && body.description === description;
});

const server = await createNativeAppServer({ uiRoot: resolve(process.env.BUTLER_SMOKE_UI_ROOT ?? "packages/butler-app/client/ui/dist") });
let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;
try {
  const { projectId } = await seedCanonBoard(server);
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "ko", appearance_theme: "light" }) });
  browser = await launchSmokeBrowser();
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: "reduce" });
  const page = await context.newPage();
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  try {
    await server.signIn(context);
    await page.goto(server.url, { waitUntil: "load" });
    await openCanonBoard(page);
    await selectBoardPlan(page, "백로그");
    const cdp = await context.newCDPSession(page);
    await openDialog(page);
    await selectionAfterClick(page);
    await imeAfterKeys(page, cdp);
    await slashWhileComposing(page, cdp);
    await firstClickKeepsScroll(page);
    await exactText(page);
    await draftLifecycle(page, server, projectId);
    await failedSave(page, server, projectId);
    await detailDescription(page, cdp, server, projectId);
    await narrowDraftList(page);
    assert.deepEqual(errors, [], "No renderer errors");
    assert.equal(server.stubModelCalls.length, 0);
    console.log(JSON.stringify({ result: "PASS", cases: ["a", "b", "c", "d", "e", "f", "g", "h", "i"] }));
  } finally { await context.close(); }
} finally { await browser?.close(); await server.stop(); }

async function openDialog(page: Page): Promise<void> {
  await page.locator('[data-test-class="canon-board"] [data-canon-backlog]').getByRole("button", { name: "새 과제", exact: true }).click();
}

async function switchMode(page: Page, item: "마크다운으로 편집" | "서식으로 편집", scope: Locator = dialogOf(page)): Promise<void> {
  await scope.getByRole("button", { name: "더보기", exact: true }).click();
  await page.getByRole("menuitem", { name: item, exact: true }).click();
  await page.getByRole("menu").waitFor({ state: "hidden" });
}

/** Replaces the description through Markdown mode. */
async function writeMarkdown(page: Page, markdown: string): Promise<void> {
  await switchMode(page, "마크다운으로 편집");
  await editorOf(page).fill(markdown);
  await switchMode(page, "서식으로 편집");
}

async function readMarkdown(page: Page): Promise<string> {
  await switchMode(page, "마크다운으로 편집");
  const value = await editorOf(page).inputValue();
  await switchMode(page, "서식으로 편집");
  return value;
}

async function selectionAfterClick(page: Page): Promise<void> {
  await writeMarkdown(page, "## 문제\n\n목록이 **10초 넘게** 비어 있습니다.");
  const words = await editorOf(page).locator("strong").boundingBox();
  assert(words);
  await page.mouse.move(words.x + 0.5, words.y + words.height / 2);
  await page.mouse.down();
  await page.mouse.move(words.x + words.width - 0.5, words.y + words.height / 2, { steps: 5 });
  await page.mouse.up();
  assert.equal(await page.evaluate(() => getSelection()!.toString()), "10초 넘게");
  await dialogOf(page).getByRole("button", { name: "본문", exact: true }).click();
  await page.getByRole("menu").waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("menu").waitFor({ state: "hidden" });
  const heading = editorOf(page).locator("h2");
  const box = await heading.boundingBox();
  assert(box);
  await heading.click({ position: { x: box.width - 2, y: box.height / 2 } });
  await page.keyboard.press(lineEnd);
  await page.keyboard.press("Enter");
  await page.keyboard.type("/");
  await slashMenu(page).waitFor();
  assert.equal(await editorOf(page).locator("strong").textContent(), "10초 넘게");
  assert.deepEqual((await blocks(page)).slice(0, 2), [["H2", "문제"], ["P", "/"]]);
}

async function imeAfterKeys(page: Page, cdp: CDPSession): Promise<void> {
  const ime = chromiumIme(page, cdp);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Backspace");
  for (const key of hangulKeys("원격 접속")) await ime.press(key);
  await ime.commit();
  await editorOf(page).getByText("원격 접속", { exact: true }).waitFor();
  assert.deepEqual((await blocks(page))[1], ["P", "원격 접속"]);
}

async function slashWhileComposing(page: Page, cdp: CDPSession): Promise<void> {
  const ime = chromiumIme(page, cdp);
  await page.keyboard.press("Enter");
  await page.keyboard.type("/");
  for (const key of hangulKeys("인용")) await ime.press(key);
  // The keys an IME takes for itself arrive as key code 229.
  for (const [key, code] of [["Enter", "Enter"], ["ArrowDown", "ArrowDown"], ["ArrowUp", "ArrowUp"]]) {
    await cdp.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: 229, nativeVirtualKeyCode: 229 });
    await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: 229, nativeVirtualKeyCode: 229 });
  }
  await slashMenu(page).waitFor();
  assert.equal(await editorOf(page).locator("blockquote").count(), 0, "IME keys do not pick a row");
  assert.deepEqual((await blocks(page))[2], ["P", "/인용"]);
  await ime.commit();
  await page.keyboard.press("Enter");
  await editorOf(page).locator("blockquote").waitFor();
  await slashMenu(page).waitFor({ state: "hidden" });
}

async function firstClickKeepsScroll(page: Page): Promise<void> {
  await writeMarkdown(page, Array.from({ length: 60 }, (_, index) => `긴 설명 ${index + 1}`).join("\n\n"));
  const scroller = dialogOf(page).locator("[data-scroll-fade]").filter({ has: page.getByRole("textbox", { name: "설명", exact: true }) }).last();
  const top = await scroller.evaluate(element => { element.scrollTop = 200; return element.scrollTop; });
  assert(top > 0, "The description is longer than the dialog");
  const box = await scroller.boundingBox();
  assert(box);
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await nextFrames(page);
  assert.equal(await editorOf(page).evaluate(root => root === document.activeElement), true);
  assert.equal(await scroller.evaluate(element => element.scrollTop), top);
  assert.equal(await scroller.getAttribute("data-focus-ring-host"), null);
}

async function exactText(page: Page): Promise<void> {
  const head = "* one\n* two\n\n|a|b|\n|-|-|\n|1|2|\n\n- [ ] 할 일\n\n";
  const written = `${head}끝 \\(x_{1}\\) a * b  \n줄\n`;
  await writeMarkdown(page, written);
  assert.equal(await readMarkdown(page), written);
  const last = editorOf(page).locator(":scope > p").last();
  const box = await last.boundingBox();
  assert(box);
  await last.click({ position: { x: box.width - 2, y: box.height - 4 } });
  await page.keyboard.press(lineEnd);
  await page.keyboard.type("!");
  assert.equal(await readMarkdown(page), written.replace("줄", "줄!"));
}

/** Types after the last character of the description. */
async function typeAtEnd(page: Page, text: string, editor: Locator = editorOf(page)): Promise<void> {
  await editor.press(process.platform === "darwin" ? "Meta+ArrowDown" : "Control+End");
  await page.keyboard.type(text);
}

async function draftLifecycle(page: Page, server: NativeAppServerHandle, projectId: string): Promise<void> {
  const title = "초안 과제", text = "초안 내용";
  await writeMarkdown(page, text);
  const saved = savedAs(page, title, text);
  await titleOf(page).fill(title);
  assert((await saved).ok());
  await dialogOf(page).getByText(/^저장됨 /u).waitFor();
  await typeAtEnd(page, " 하나");
  await dialogOf(page).getByRole("button", { name: "닫기", exact: true }).click();
  await dialogOf(page).waitFor({ state: "hidden" });
  await openDialog(page);
  await page.getByRole("alertdialog").getByRole("button", { name: "이어서 쓰기", exact: true }).click();
  assert.equal(await titleOf(page).inputValue(), title);
  assert.equal(await editorOf(page).textContent(), `${text} 하나`);
  await typeAtEnd(page, " 둘");
  await dialogOf(page).getByRole("button", { name: "임시 저장", exact: true }).click();
  await waitToast(page, "초안으로 저장했습니다");
  await dialogOf(page).waitFor({ state: "hidden" });
  await openDialog(page);
  await dialogOf(page).getByRole("button", { name: "초안 1", exact: true }).click();
  assert.equal(await page.getByRole("alertdialog").count(), 0);
  await page.locator('[data-slot="popover-content"]').getByText(title, { exact: true }).click();
  await editorOf(page).getByText(`${text} 하나 둘`, { exact: true }).waitFor();
  assert.equal(await titleOf(page).inputValue(), title);
  const created = page.waitForResponse(response => response.request().method() === "POST" && new URL(response.url()).pathname.endsWith("/canon/epics"));
  const deleted = page.waitForResponse(response => response.request().method() === "DELETE" && /\/canon\/drafts\/[^/]+$/u.test(new URL(response.url()).pathname));
  await typeAtEnd(page, " 셋");
  await dialogOf(page).getByRole("button", { name: "만들기", exact: true }).click();
  const epic = (await (await created).json()).data as EpicDetail;
  assert.equal((await server.api<EpicDetail>(`/canon/epics/${epic.id}`)).description, `${text} 하나 둘 셋`);
  assert((await deleted).ok());
  assert.deepEqual(await listDrafts(server, projectId), []);
  await closeCanonAside(page);
}

async function failedSave(page: Page, server: NativeAppServerHandle, projectId: string): Promise<void> {
  const route = "**/projects/*/canon/drafts";
  await page.route(route, request => request.request().method() === "POST"
    ? request.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: { code: "internal" } }) })
    : request.continue());
  await openDialog(page);
  await titleOf(page).fill("저장 실패 초안");
  await dialogOf(page).getByRole("status").filter({ hasText: "저장 안 됨" }).waitFor();
  const refused = page.waitForResponse(response => response.request().method() === "POST" && response.status() === 500);
  await dialogOf(page).getByRole("button", { name: "닫기", exact: true }).click();
  await refused;
  await waitToast(page, "저장 안 됨");
  assert.equal(await titleOf(page).inputValue(), "저장 실패 초안");
  await page.unroute(route);
  await dialogOf(page).getByRole("button", { name: "닫기", exact: true }).click();
  await dialogOf(page).waitFor({ state: "hidden" });
  assert.deepEqual((await listDrafts(server, projectId)).map(draft => draft.body.title), ["저장 실패 초안"]);
}

/** The open task of the detail pane and its description editor. */
function detailOf(page: Page) {
  const detail = page.locator('[data-test-class="canon-epic-detail"]');
  return {
    detail,
    editor: detail.getByRole("textbox", { name: "설명", exact: true }),
    trigger: detail.getByRole("button", { name: "설명 편집", exact: true }),
    save: detail.getByRole("button", { name: "저장", exact: true }),
  };
}

async function detailDescription(page: Page, cdp: CDPSession, server: NativeAppServerHandle, projectId: string): Promise<void> {
  const source = "* one\n* two\n\n|a|b|\n|-|-|\n|1|2|\n\n끝 \\(x_{1}\\) a * b  \n줄\n";
  const epic = await server.api<EpicDetail>(`/projects/${projectId}/canon/epics`, {
    method: "POST", body: JSON.stringify({ title: "설명 편집 과제", description: source }),
  });
  const card = page.locator(`[data-test-class="canon-board"] [data-kanban-item="${epic.id}"]`);
  await card.waitFor();
  await card.getByRole("button").first().click();
  const path = `/canon/epics/${epic.id}`;
  let writes = 0;
  page.on("request", request => { if (request.method() === "PATCH" && new URL(request.url()).pathname === path) writes++; });
  await unchangedDescription(page, server, epic, () => writes);
  await editedDescription(page, cdp, server, epic.id, source, () => writes);
  await cancelledDescription(page, server, epic.id, () => writes);
  await conflictingDescription(page, server, epic.id);
  await closeCanonAside(page);
}

async function unchangedDescription(page: Page, server: NativeAppServerHandle, epic: EpicDetail, writes: () => number): Promise<void> {
  const { editor, trigger, save } = detailOf(page);
  for (const leave of [() => save.click(), () => editor.press("Escape")]) {
    await trigger.click();
    await assertFocused(editor);
    await leave();
    await editor.waitFor({ state: "hidden" });
    assert.equal(writes(), 0);
    assert.equal((await server.api<EpicDetail>(`/canon/epics/${epic.id}`)).revision, epic.revision);
  }
}

async function editedDescription(page: Page, cdp: CDPSession, server: NativeAppServerHandle, id: string, source: string, writes: () => number): Promise<void> {
  const { detail, editor, trigger } = detailOf(page);
  const ime = chromiumIme(page, cdp);
  await trigger.click();
  await assertFocused(editor);
  await typeAtEnd(page, "", editor);
  await page.keyboard.press("Enter");
  for (const key of hangulKeys("원격 접속")) await ime.press(key);
  await switchMode(page, "마크다운으로 편집", detail);
  const typed = await editor.inputValue();
  assert(typed.startsWith(source.slice(0, source.indexOf("줄") + 1)), typed);
  assert(typed.includes("원격 접속"), typed);
  await switchMode(page, "서식으로 편집", detail);
  assert.equal(await page.getByRole("alertdialog").count(), 0);
  await typeAtEnd(page, "", editor);
  await page.keyboard.press("Enter");
  await page.keyboard.type("/");
  await slashMenu(page).waitFor();
  await page.keyboard.press("Escape");
  await slashMenu(page).waitFor({ state: "hidden" });
  assert.equal(await editor.count(), 1, "Escape closes only the menu");
  await page.keyboard.press("Backspace");
  await page.keyboard.type("/인용");
  await page.keyboard.press("Enter");
  await editor.locator("blockquote").waitFor();
  await page.keyboard.type("인용문");
  const saved = page.waitForResponse(response => response.request().method() === "PATCH" && new URL(response.url()).pathname === `/canon/epics/${id}`);
  await page.keyboard.press("Control+Enter");
  assert((await saved).ok());
  await editor.waitFor({ state: "hidden" });
  assert.equal(writes(), 1);
  const stored = (await server.api<EpicDetail>(`/canon/epics/${id}`)).description;
  assert(stored.startsWith(source.slice(0, source.indexOf("끝"))), stored);
  assert(stored.includes("원격 접속") && stored.includes("> 인용문"), stored);
}

async function cancelledDescription(page: Page, server: NativeAppServerHandle, id: string, writes: () => number): Promise<void> {
  const { detail, editor, trigger } = detailOf(page);
  const before = (await server.api<EpicDetail>(`/canon/epics/${id}`)).description;
  const count = writes();
  await trigger.click();
  await assertFocused(editor);
  assert.equal(await editor.locator("blockquote").textContent(), "인용문");
  await typeAtEnd(page, " 취소", editor);
  await detail.getByRole("button", { name: "취소", exact: true }).click();
  await editor.waitFor({ state: "hidden" });
  assert.equal(writes(), count);
  assert.equal(await page.getByRole("alertdialog").count(), 0);
  assert.equal((await server.api<EpicDetail>(`/canon/epics/${id}`)).description, before);
}

async function conflictingDescription(page: Page, server: NativeAppServerHandle, id: string): Promise<void> {
  const { detail, editor, trigger, save } = detailOf(page);
  const read = () => server.api<EpicDetail>(`/canon/epics/${id}`);
  const patched = () => page.waitForResponse(response => response.request().method() === "PATCH" && new URL(response.url()).pathname === `/canon/epics/${id}`);
  await trigger.click();
  await assertFocused(editor);
  await typeAtEnd(page, " 내 글", editor);
  await server.api(`/canon/epics/${id}`, { method: "PATCH", body: JSON.stringify({ expected_revision: (await read()).revision, description: "다른 사람의 글" }) });
  const conflict = patched();
  await save.click();
  assert.equal((await conflict).status(), 409);
  await detail.getByText("설명: 다른 사람의 글", { exact: true }).waitFor();
  await assertFocused(editor);
  assert((await editor.textContent())?.includes("내 글"));
  assert.equal((await read()).description, "다른 사람의 글");
  const saved = patched();
  await save.click();
  assert((await saved).ok());
  await editor.waitFor({ state: "hidden" });
  assert((await read()).description.includes("내 글"));
}

async function narrowDraftList(page: Page): Promise<void> {
  await openDialog(page);
  await page.getByRole("alertdialog").getByRole("button", { name: "새로 쓰기", exact: true }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await dialogOf(page).getByRole("button", { name: "초안 1", exact: true }).click();
  const list = page.locator('[data-slot="popover-content"]');
  await list.waitFor();
  await list.evaluate(element => Promise.all(element.getAnimations().map(animation => animation.finished)));
  const inside = await dialogOf(page).boundingBox(), box = await list.boundingBox();
  assert(inside && box && within(box, inside), `The draft list stays inside the dialog: ${JSON.stringify({ box, inside })}`);
}

function within(box: NonNullable<Awaited<ReturnType<Locator["boundingBox"]>>>, outer: typeof box): boolean {
  return box.x >= outer.x && box.y >= outer.y && box.x + box.width <= outer.x + outer.width && box.y + box.height <= outer.y + outer.height;
}
