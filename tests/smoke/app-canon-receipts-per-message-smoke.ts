import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import type { Locator, Page } from "playwright";
import { createNativeAppServer, type StubModelRequest } from "../support/native-app-server.ts";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";

const messageA = "남은 일 과제로 등록해 줘";
const messageB = "상세페이지 과제도 추가해 줘";
const messageC = "첫 과제 이름을 바꿔 줘";
const replyA = "A 등록 완료";
const replyB = "B 등록 완료";
const replyC = "C 변경 제안";
const titlesA = Array.from({ length: 7 }, (_, index) => `과제 A${index + 1}`);
const titlesB = ["과제 B1"];
const assistantRows = '[data-test-class~="message"][data-test-class~="assistant"]';
const epicCards = '[data-test-class="chat-epic-cards"] [data-kanban-item]';

type StubMessage = { role: string; content: string | null };
function turn(request: StubModelRequest) {
  if (!request.stream || !Array.isArray(request.body.tools)) return;
  const messages = JSON.stringify(request.messages);
  if (messages.includes(messageC)) return "C";
  if (messages.includes(messageB)) return "B";
  if (messages.includes(messageA)) return "A";
}

function boundEpicIds(request: StubModelRequest) {
  const result = (request.messages as StubMessage[]).findLast(message => message.role === "tool");
  const output = JSON.parse(result?.content ?? "{}") as { bound?: string[]; output?: { bound?: string[] } };
  return (output.output?.bound ?? output.bound ?? []).map(ref => ref.replace(/^canon:epic\//u, ""));
}

const epicBlocks = (ids: string[]) => ({ name: "answer_blocks", arguments: { v: 2, blocks: [{ type: "epics", project_id: projectId, ids }] } });

/** Holds matching reads until released, so an old or late one is a state, not a race. */
async function holdReads(page: Page, url: RegExp) {
  const arrived = Promise.withResolvers<void>();
  const released = Promise.withResolvers<void>();
  await page.route(url, async route => {
    if (route.request().method() === "GET") { arrived.resolve(); await released.promise; }
    await route.continue();
  });
  return { arrived: arrived.promise, release: () => released.resolve() };
}

const proposalRead = /\/canon\/proposals\/[^/]+$/u;
let projectId = "";
let idsA: string[] = [];
let revisionA1: unknown;
const rounds = { A: 0, B: 0, C: 0 };
const server = await createNativeAppServer({
  uiRoot: resolve(process.env.BUTLER_SMOKE_UI_ROOT ?? "packages/butler-app/client/ui/dist"),
  config: { user: { language: "ko" } },
  stubReply: () => "",
  stubTextStream: async function* (request) {
    const current = turn(request);
    if (current === "B") await Bun.sleep(4_000);
    yield current ? { A: replyA, B: replyB, C: replyC }[current] : "";
  },
  stubToolCall: request => {
    const current = turn(request);
    if (!current) return null;
    const round = rounds[current]++;
    if (current === "C") {
      if (round === 0) return {
        name: "canon_propose",
        arguments: { project_id: projectId, summary: "이름 변경", changes: [{ op: "epic.edit", id: idsA[0], expected_revision: revisionA1, title: "과제 A1 새 이름" }] },
      };
      return round === 1 ? epicBlocks(idsA.slice(0, 2)) : null;
    }
    if (round === 0) return {
      name: "canon_propose",
      arguments: {
        project_id: projectId,
        summary: current === "A" ? "남은 일 등록" : "상세페이지 과제 추가",
        changes: (current === "A" ? titlesA : titlesB).map(title => ({ op: "epic.create", title })),
      },
    };
    if (current === "A" && round === 1) {
      idsA = boundEpicIds(request);
      return epicBlocks(idsA);
    }
    return null;
  },
});

/** 과제 ids of a reply by place: the receipt box or the list inside the answer. */
const placeCards = (row: Locator) => row.evaluate(node => {
  const ids = (cards: Element[]) => cards.map(card => card.getAttribute("data-kanban-item"));
  const [box, answer] = [[], []] as Element[][];
  for (const card of node.querySelectorAll("[data-kanban-item]")) (card.closest('[data-test-class="canon-proposal-card"]') ? box : answer).push(card);
  return { box: ids(box), answer: ids(answer) };
});

/** Records every DOM change that leaves one of the 과제 without a card, or with two. */
const watchCards = (row: Locator, ids: string[]) => row.evaluateHandle((node, ids) => {
  const gaps: string[][] = [];
  new MutationObserver(() => {
    const wrong = ids.filter(id => node.querySelectorAll(`[data-kanban-item="${id}"]`).length !== 1);
    if (wrong.length) gaps.push(wrong);
  }).observe(node, { childList: true, subtree: true });
  return gaps;
}, ids);

async function sampleTurnB(page: Page, rowA: Locator, rowB: Locator, sentAt: number) {
  const expected = JSON.stringify([...idsA].sort());
  const deadline = sentAt + 30_000;
  let mismatch: (string | null)[] | undefined;
  for (;;) {
    const finished = await rowB.isVisible();
    const ids = await rowA.evaluateAll(([row]) =>
      Array.from(row?.querySelectorAll("[data-kanban-item]") ?? [], card => card.getAttribute("data-kanban-item")).sort());
    if (JSON.stringify(ids) !== expected) mismatch ??= ids;
    if (finished) return mismatch;
    assert(performance.now() < deadline, "Step 4: B reply did not become visible");
    await page.waitForTimeout(100);
  }
}

async function exercise(page: Page) {
  const assistant = (reply: string) => page.locator(assistantRows).filter({ has: page.getByText(reply, { exact: true }) });
  const cardTitles = async (reply: string) => {
    const cards = assistant(reply).locator(epicCards);
    const titles = await cards.locator('[data-test-class="canon-epic-title"]').allTextContents();
    return titles.sort();
  };
  const expectA = titlesA;
  const expectB = titlesB;
  const send = async (text: string) => {
    await page.locator('[contenteditable="true"]').fill(text);
    await page.getByRole("button", { name: "전송", exact: true }).click();
  };

  await page.goto(server.url);
  await page.locator('[data-slot="composer-compact-preview"]').click();
  const lateBox = await holdReads(page, proposalRead);
  await send(messageA);
  await assistant(replyA).waitFor();
  await lateBox.arrived;
  await assistant(replyA).getByText(titlesA[6], { exact: true }).waitFor();
  await assistant(replyA).locator('[data-test-class="canon-proposal-card"] [data-kanban-item]').nth(6).waitFor();
  assert.deepEqual(await placeCards(assistant(replyA)), { box: idsA, answer: [] }, "Step 2: the box has its place while its proposal is late");
  const gapsA = await watchCards(assistant(replyA), idsA);
  lateBox.release();
  await assistant(replyA).locator('[data-test-class="canon-proposal-card"][data-state="applied"]').getByText("과제 7개 등록", { exact: true }).waitFor();
  assert.deepEqual(await gapsA.jsonValue(), [], "Step 2: each 과제 keeps exactly one card when the proposal arrives");
  console.log("Step 2 PASS: A reply, late box");

  assert.deepEqual(await cardTitles(replyA), expectA, "Step 3: A cards");
  console.log("Step 3 PASS: A has 7 cards");

  await page.locator('[contenteditable="true"]').fill(messageB);
  const sentAt = performance.now();
  const sendB = page.getByRole("button", { name: "전송", exact: true }).click();
  const [, mismatch] = await Promise.all([sendB, sampleTurnB(page, assistant(replyA), assistant(replyB), sentAt)]);
  assert.equal(mismatch, undefined, `Step 4: A must keep exactly its seven epic IDs throughout turn B (${JSON.stringify(mismatch)})`);
  console.log("Step 4 PASS: B reply");

  await assistant(replyB).getByText(titlesB[0], { exact: true }).waitFor();
  assert.deepEqual(await Promise.all([cardTitles(replyA), cardTitles(replyB)]), [expectA, expectB], "Step 5: live cards by reply");
  console.log("Step 5 PASS: A has 7 cards and B has 1");

  const { revision, session_ids: [chat] } = await server.api<{ revision: unknown; session_ids: string[] }>(`/canon/epics/${idsA[0]}`);
  revisionA1 = revision;
  await server.api(`/sessions/${chat}/controls`, { method: "PATCH", body: JSON.stringify({ access_mode: "ask_first" }) });
  await page.reload();
  await Promise.all([
    assistant(replyA).getByText(titlesA[6], { exact: true }).waitFor(),
    assistant(replyB).getByText(titlesB[0], { exact: true }).waitFor(),
  ]);
  assert.deepEqual(await Promise.all([cardTitles(replyA), cardTitles(replyB)]), [expectA, expectB], "Step 6: reloaded cards by reply");
  console.log("Step 6 PASS: A has 7 cards and B has 1 after reopening");

  await page.locator('[data-slot="composer-compact-preview"]').click();
  await send(messageC);
  const reply = assistant(replyC);
  const shown = idsA.slice(0, 2);
  const accept = reply.locator('[data-test-class="canon-proposal-card"][data-state="open"]').getByRole("button", { name: "반영", exact: true });
  await accept.waitFor();
  await reply.locator("[data-kanban-item]").nth(1).waitFor();
  assert.deepEqual(await placeCards(reply), { box: [], answer: shown }, "Step 7: an open draft leaves the answer's cards");
  const oldView = await holdReads(page, /\/session-view\?/u);
  const lateReceipt = await holdReads(page, proposalRead);
  const gapsC = await watchCards(reply, shown);
  await accept.click();
  await lateReceipt.arrived;
  assert.deepEqual(await placeCards(reply), { box: [], answer: shown }, "Step 7: the answer keeps its cards until the box has them");
  lateReceipt.release();
  await reply.locator('[data-test-class="canon-proposal-card"][data-state="applied"] [data-kanban-item]').waitFor();
  const applied = { box: shown.slice(0, 1), answer: shown.slice(1) };
  assert.deepEqual(await placeCards(reply), applied, "Step 7: the box takes the changed 과제 out of the answer");
  assert.deepEqual(await gapsC.jsonValue(), [], "Step 7: each 과제 keeps exactly one card on 반영");
  oldView.release();
  // 반영 refreshes the chat, and the saved copy then names the receipt's 과제.
  await page.waitForFunction(names => Object.values(localStorage).some(saved => saved.includes(names)), `"epic_ids":${JSON.stringify(shown.slice(0, 1))}`);
  const lateView = await holdReads(page, /\/session-view\?/u);
  const lateBoxAgain = await holdReads(page, proposalRead);
  await page.reload();
  await Promise.all([lateView.arrived, lateBoxAgain.arrived]);
  await reply.locator('[data-test-class="canon-proposal-card"][data-state="reading"] [data-kanban-item]').waitFor();
  assert.deepEqual(await placeCards(reply), applied, "Step 8: the saved chat already holds the box's place");
  lateView.release();
  lateBoxAgain.release();
  await reply.locator('[data-test-class="canon-proposal-card"][data-state="applied"] [data-kanban-item]').waitFor();
  assert.deepEqual(await placeCards(reply), applied, "Step 8: reopening shows the same cards");
  await page.unrouteAll({ behavior: "wait" });
  console.log("Step 8 PASS: 반영 shows each 과제 once, live and after reopening");

  // A chat view that names other 과제 than the proposal: the proposal wins.
  await page.route(/\/session-view\?/u, async route => {
    const { pathname, search } = new URL(route.request().url());
    const view = await server.api<{ canon_proposals: { epic_ids: string[] }[] }>(pathname + search);
    for (const anchor of view.canon_proposals) if (anchor.epic_ids.join() === shown[0]) anchor.epic_ids = shown;
    await route.fulfill({ json: { data: view } });
  });
  const lateProposal = await holdReads(page, proposalRead);
  await page.reload();
  await lateProposal.arrived;
  await reply.locator('[data-test-class="canon-proposal-card"][data-state="reading"] [data-kanban-item]').nth(1).waitFor();
  assert.deepEqual(await placeCards(reply), { box: shown, answer: [] }, "Step 9: the chat's ids hold the place");
  const gapsOther = await watchCards(reply, shown);
  lateProposal.release();
  await reply.locator('[data-test-class="canon-proposal-card"][data-state="applied"] [data-kanban-item]').waitFor();
  assert.deepEqual(await placeCards(reply), applied, "Step 9: the proposal wins over the chat's ids");
  assert.deepEqual(await gapsOther.jsonValue(), [], "Step 9: each 과제 keeps exactly one card when they differ");
  console.log("Step 9 PASS: the proposal decides");

  await page.unrouteAll({ behavior: "wait" });
  await page.route(proposalRead, route => route.fulfill({ status: 500, json: { error: { code: "unavailable" } } }));
  await page.reload();
  await reply.locator('[data-test-class="answer-blocks"] [data-kanban-item]').nth(1).waitFor();
  assert.deepEqual(await placeCards(reply), { box: [], answer: shown }, "Step 10: a proposal that cannot be read leaves the cards in the answer");
  console.log("Step 10 PASS: failed read");
}

let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;
try {
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ access_mode: "full_access", language: "ko" }) });
  const { project } = await server.api<{ project: { id: string } }>("/projects", {
    method: "POST", body: JSON.stringify({ source: "scratch", display_name: "과제 등록" }),
  });
  projectId = project.id;
  console.log("Step 1 PASS: full access, Korean, scratch project");
  browser = await launchSmokeBrowser();
  const context = await browser.newContext({ viewport: { width: 1440, height: 1100 }, reducedMotion: "reduce" });
  await server.signIn(context);
  await exercise(await context.newPage());
} finally {
  try { await browser?.close(); } finally { await server.stop(); }
}
