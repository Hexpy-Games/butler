// Real native gateway, stub model, built UI: plan mode from the + menu to an accepted proposal.
import { Database } from "bun:sqlite";
import { strict as assert } from "node:assert";
import { join } from "node:path";
import type { Locator, Page } from "playwright";
import { getAppCopy } from "../../packages/butler-i18n/src/index.ts";
import { createNativeAppServer, type NativeAppServerOptions } from "../support/native-app-server.ts";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";

const copy = getAppCopy("ko-KR");
const request = "회의 메모를 주제별로 정리해 줘.";
const revision = "요약은 표로 만들어 줘.";
const newChatRequest = "독서 목록을 정리해 줘.";
const followUp = "고마워.";
const carryOut = "이 계획대로 진행해 주세요.";
const done = "정리를 마쳤습니다.";
const first = { title: "회의 메모 정리",
  lines: ["메모 12개를 확인했습니다.", "주제별 폴더를 만듭니다.", "메모를 옮기고 목록을 씁니다."] };
const second = { title: "회의 메모 표 정리",
  lines: ["메모 12개를 다시 확인했습니다.", "주제별 폴더를 만듭니다.", "요약 표를 씁니다."] };

const proposalFor = (messages: unknown[]) => JSON.stringify(messages).includes(revision) ? second : first;

const stub: NativeAppServerOptions = {
  config: { user: { name: "Smoke", language: "ko" } },
  stubReply: async call => {
    if (!call.stream || !Array.isArray(call.body.tools) || call.body.tools.length === 0) return "{}";
    if (!JSON.stringify(call.messages).includes("Plan mode is on for this turn")) return done;
    return marked(call.messages) ? proposalFor(call.messages).lines.join("\n\n") : "";
  },
  stubToolCall: call => {
    if (!call.stream || !Array.isArray(call.body.tools) || call.body.tools.length === 0) return null;
    if (!JSON.stringify(call.messages).includes("Plan mode is on for this turn") || marked(call.messages)) return null;
    return { name: "propose_plan", arguments: { title: proposalFor(call.messages).title } };
  },
};

function marked(messages: unknown[]): boolean {
  return (messages.at(-1) as { role?: string } | undefined)?.role === "tool";
}

const server = await createNativeAppServer(stub);
const database = join(server.butlerData, "app-server/butler-client.sqlite");
let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;
let page: Page | undefined;
try {
  console.log(JSON.stringify({ agentPid: server.pid }));
  await server.api("/settings", { method: "PATCH",
    body: JSON.stringify({ language: "ko", collapse_message_box: false }) });
  browser = await launchSmokeBrowser();
  page = await browser.newPage({ viewport: { width: 1280, height: 1000 } });
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  await server.signIn(page);
  await page.addInitScript(() => {
    if (localStorage.getItem("butler:app-ui-state:v1")) return;
    localStorage.setItem("butler:app-ui-state:v1", JSON.stringify({ schema: "butler.app-ui-state.v1",
      cached_at: new Date().toISOString(), active_session_id: "general", left_open: true, right_open: false }));
  });
  await page.goto(server.url);
  await turnModeOnAndReload(page);
  step("1: mode on from the + menu, kept after reload");
  const older = await propose(page);
  step("2: card with title, full text and both buttons");
  const newer = await askForChanges(page, older);
  step("3: request for changes made a new card, the old one has no buttons");
  await accept(page, newer);
  step("4: accepted, mode off, one new turn, next message without plan mode");
  await oldPlanCard(page);
  step("5: old saved plan card shows its document without buttons");
  const chatId = await newChat(page);
  step("6: new chat keeps the mode through its first send");
  await server.api(`/sessions/${chatId}/controls`, { method: "PATCH", body: JSON.stringify({ plan_mode: false }) });
  await badge(page).waitFor({ state: "detached" });
  step("7: mode turned off elsewhere removes the badge without a reload");
  assert.deepEqual(errors, [], "no page errors");
  console.log(JSON.stringify({ result: "PASS", steps: 7, modelCalls: server.stubModelCalls.length }));
} catch (error) {
  console.error(JSON.stringify({ body: await page?.locator("body").innerText().catch(() => null),
    modelCalls: server.stubModelCalls.length }));
  console.error(server.diagnostics?.() ?? "");
  throw error;
} finally {
  try { await browser?.close(); } finally { await server.stop(); }
}

function step(name: string) { console.log(`ok ${name}`); }
function badge(page: Page) { return page.locator('[data-test-class="composer-plan-mode-badge"]'); }
function cards(page: Page) { return page.locator('[data-test-class="plan-proposal-card"]'); }
function button(card: Locator, name: string) { return card.getByRole("button", { name, exact: true }); }

async function turnModeOn(page: Page) {
  assert.equal(await badge(page).count(), 0, "mode starts off");
  await page.locator('[data-test-class="attachment-button"]').click();
  await page.locator('[data-slot="option-menu-item"]').filter({ hasText: copy.composer.planMode }).click();
  await badge(page).waitFor();
}

async function turnModeOnAndReload(page: Page) {
  const saved = page.waitForResponse(response => response.url().endsWith("/sessions/general/controls")
    && response.request().method() === "PATCH");
  await turnModeOn(page);
  assert.equal((await saved).status(), 200);
  await page.reload();
  await badge(page).waitFor();
}

async function send(page: Page, text: string) {
  await page.locator('[contenteditable="true"]').first().fill(text);
  await page.locator('[data-test-class="composer-send-button"]').click();
}

async function assertCard(card: Locator, proposal: typeof first) {
  await card.getByText(proposal.title, { exact: true }).waitFor();
  for (const line of proposal.lines) await card.getByText(line, { exact: true }).waitFor();
  await button(card, copy.composer.proposalRevise).waitFor();
  await button(card, copy.composer.planAccept).waitFor();
}

async function propose(page: Page): Promise<Locator> {
  await send(page, request);
  const card = page.getByRole("region", { name: first.title, exact: true });
  await assertCard(card, first);
  return card;
}

async function askForChanges(page: Page, older: Locator): Promise<Locator> {
  await button(older, copy.composer.proposalRevise).click();
  const target = page.locator('[data-test-class="composer-proposal-revision"]');
  await target.getByText(first.title, { exact: true }).waitFor();
  await send(page, revision);
  const card = page.getByRole("region", { name: second.title, exact: true });
  await assertCard(card, second);
  await target.waitFor({ state: "detached" });
  assert.equal(await cards(page).count(), 2);
  assert.equal(await older.getByRole("button", { name: copy.composer.planAccept, exact: true }).count(), 0);
  assert.equal(await older.getByRole("button", { name: copy.composer.proposalRevise, exact: true }).count(), 0);
  return card;
}

async function accept(page: Page, card: Locator) {
  const before = turns("general").length;
  await button(card, copy.composer.planAccept).click();
  await card.getByText(copy.composer.proposalAccepted, { exact: true }).waitFor();
  await badge(page).waitFor({ state: "detached" });
  await page.getByText(done, { exact: true }).waitFor();
  assert.equal(await button(card, copy.composer.planAccept).count(), 0);
  assert.equal(await button(card, copy.composer.proposalRevise).count(), 0);
  const accepted = turns("general");
  assert.equal(accepted.length, before + 1, "accept starts exactly one turn");
  assert.deepEqual(accepted.at(-1), { text: carryOut, planMode: false });
  await send(page, followUp);
  await page.getByText(done, { exact: true }).nth(1).waitFor();
  // Streamed text shows before the reply is stored; the next step rewrites the stored row.
  await delivered("general");
  assert.equal(turns("general").length, before + 2);
  assert.deepEqual(turns("general").at(-1), { text: followUp, planMode: false });
}

async function oldPlanCard(page: Page) {
  const saved = { id: "saved-plan", title: "예전 계획", status: "active", body: "예전 계획의 본문입니다." };
  const db = openDatabase();
  try {
    const reply = db.query<{ id: string }, [string]>("UPDATE messages SET plan_json=?1 WHERE rowid="
      + "(SELECT MAX(rowid) FROM messages WHERE chat_id='general' AND role='assistant') RETURNING id")
      .get(JSON.stringify({ kind: "plan", ...saved }));
    assert(reply, "a reply to put the card on");
    // An earlier agent also left the card, in this form, on the reply in its event log, which the page replays.
    const events = db.query("UPDATE events SET payload_json=json_set(payload_json,'$.message.plan_document',json(?1)) "
      + "WHERE json_extract(payload_json,'$.message.id')=?2").run(JSON.stringify(saved), reply.id);
    assert(events.changes > 0, "the event log carries the reply");
  } finally { db.close(); }
  await page.reload();
  const document = page.locator('[data-test-class="plan-document-message"]');
  await document.getByText(saved.title, { exact: true }).waitFor();
  await document.getByText(saved.body, { exact: true }).waitFor();
  assert.equal(await document.getByRole("button").count(), 0);
}

async function newChat(page: Page): Promise<string> {
  await page.getByRole("button", { name: copy.space.newChat, exact: true }).first().click();
  await cards(page).first().waitFor({ state: "detached" });
  await turnModeOn(page);
  const created = page.waitForResponse(response => new URL(response.url()).pathname === "/sessions"
    && response.request().method() === "POST");
  await send(page, newChatRequest);
  const chatId = ((await (await created).json()) as { data: { session: { id: string } } }).data.session.id;
  await assertCard(page.getByRole("region", { name: first.title, exact: true }), first);
  await badge(page).waitFor();
  assert.deepEqual(turns(chatId), [{ text: newChatRequest, planMode: true }]);
  return chatId;
}

/** The running agent writes the same file, so a locked moment is waited out. */
function openDatabase(): Database {
  const db = new Database(database);
  db.exec("PRAGMA busy_timeout=5000");
  return db;
}

async function delivered(chatId: string) {
  const db = openDatabase();
  try {
    const open = db.query("SELECT 1 FROM turns WHERE chat_id=?1 AND state<>'delivered'");
    for (const deadline = Date.now() + 30_000; open.get(chatId);) {
      assert(Date.now() < deadline, "turn delivered");
      await Bun.sleep(50);
    }
  } finally { db.close(); }
}

/** Each turn's message and the plan mode stored with it, oldest first. */
function turns(chatId: string): { text: string; planMode: boolean }[] {
  const db = openDatabase();
  try {
    return db.query<{ text: string; controls: string }, [string]>(
      "SELECT m.text AS text, t.execution_controls_json AS controls FROM turns t "
      + "JOIN messages m ON m.id=t.user_message_id WHERE t.chat_id=?1 ORDER BY t.rowid").all(chatId)
      .map(row => ({ text: row.text, planMode: (JSON.parse(row.controls) as { plan_mode: boolean }).plan_mode }));
  } finally { db.close(); }
}
