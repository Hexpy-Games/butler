// Real App UI with replayed gateway responses/events; no native screen or model required.
import { smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "playwright";
import { getAppCopy } from "../../packages/butler-i18n/src";
import type { ReportBlockView } from "../../packages/butler-protocol/src/answer-blocks-view";
import { sessionQuestion } from "../support/session-info-fixtures";
import type { MessageRecord } from "../../packages/butler-app/client/ui/src/app/types";
import { failedReply, initiatedMessage, installInitiatedGateway, proposal, session } from "../support/initiated-fixtures";
import { HARNESS_SS03_SUMMARY } from "../../packages/butler-app/client/ui/src/app/fixtures";
import { launchSmokeBrowser } from "../support/smoke-browser";
import { proposalDecisions, pauseDecisions, routedDecisions } from "../support/initiated-decisions";
import { probeFocusRingFrames } from "../support/focus-ring-clipping";

const output = process.env.BUTLER_INITIATED_CAPTURES;
const captions: string[] = [];
if (output) mkdirSync(output, { recursive: true });
const browser = await launchSmokeBrowser();
let cells = 0;
try {
  for (const [language, theme, width] of [
    ["ko", "light", 1440], ["ko", "dark", 1440], ["ko", "light", 390], ["ko", "dark", 390], ["en", "light", 1440],
  ] as const) {
    const page = await browser.newPage({ viewport: { width, height: 960 }, deviceScaleFactor: 2, colorScheme: theme, reducedMotion: "reduce" });
    const errors: string[] = [];
    page.on("pageerror", error => errors.push(error.message));
    const gateway = await installInitiatedGateway(page, language, theme);
    const copy = getAppCopy(language === "ko" ? "ko-KR" : "en-US");
    const labels = copy.conversation.initiated;
    await page.goto("http://127.0.0.1:43827/");
    const panels = page.locator('[data-test-class="initiated-proposal"]');
    await panels.nth(1).waitFor().catch(async error => { console.error(JSON.stringify({ errors, body: await page.locator("body").innerText() })); throw error; });
    assert.equal(await panels.count(), 2);
    console.log(JSON.stringify({ language, theme, width, stage: "proposal-pending" }));
    const firstAction = language === "ko" ? "예약 작업 · 매일 오전 7:50 · 환율·미국 증시 정리 · 10월 27일부터 · 대화로 받아요"
      : "Schedule · Daily at 7:50 AM · 환율·미국 증시 정리 · From Oct 27 · In Chats";
    await panels.first().getByText(firstAction, { exact: true }).waitFor();
    await panels.first().getByRole("button", { name: labels.dontSuggest, exact: true }).waitFor();
    assert.deepEqual(await panels.nth(0).locator("button").allTextContents(), [labels.dontSuggest, labels.noThanks, labels.soundsGood]);
    assert.deepEqual(await panels.nth(1).locator("button").allTextContents(), [labels.noThanks, labels.soundsGood]);
    for (const panel of await panels.all()) {
      const geometry = await panel.evaluate(node => {
        const action = node.querySelector('[data-slot="composer-decision-actions"]')!;
        const buttons = action.querySelectorAll("button");
        const subject = node.closest('[data-test-class="message-body"]')!;
        const card = node.closest('[data-slot="card"]')!;
        const bubble = subject.querySelector('[data-test-class="assistant-bubble"]')!;
        const actionBox = action.getBoundingClientRect();
        const actionRight = actionBox.right - parseFloat(getComputedStyle(action).paddingRight);
        return { buttonRight: buttons[buttons.length - 1].getBoundingClientRect().right, actionRight,
          buttonsInside: [...buttons].every(button => {
            const rect = button.getBoundingClientRect();
            return rect.left >= actionBox.left - 1 && rect.right <= actionRight + 1;
          }),
          left: card.getBoundingClientRect().left, bubbleLeft: bubble.getBoundingClientRect().left,
          width: card.getBoundingClientRect().width, max: Math.min(440, node.closest("article")!.getBoundingClientRect().width * .9) };
      });
      assert(Math.abs(geometry.buttonRight - geometry.actionRight) < 1, "actions align right");
      assert(geometry.buttonsInside, "buttons stay inside the actions box");
      assert(Math.abs(geometry.left - geometry.bubbleLeft) < 1, "panel aligns to bubble");
      assert(geometry.width <= geometry.max + .5, "panel respects bubble cap");
      for (const button of await panel.getByRole("button").all()) assert.deepEqual(await probeFocusRingFrames(page, () => button.focus()), []);
    }
    await capture(page, panels, "proposal-pending", "먼저 제안한 예약 작업 두 개 · 처리 전", language, theme, width);
    const captureDecision = (region: Locator, name: string, caption: string) => capture(page, region, name, caption, language, theme, width);
    await proposalDecisions(page, gateway, language, captureDecision);
    await routedDecisions(page, gateway, captureDecision, language);
    await gateway.showView(session([]));
    if (language === "en" || (width === 390 && theme === "light")) await replyCaptions(page, gateway, language, width);
    if (language === "en") {
      await retriedFailures(page, gateway);
      await gateway.showView(session([]));
      await gateway.approval();
      await page.getByText("Weekdays at 7:50 AM", { exact: true }).waitFor();
      await gateway.approval("daily");
      await page.getByText("Daily at 7:50 AM", { exact: true }).waitFor();
      assert.deepEqual(errors, []);
      await page.close(); cells++; continue;
    }
    await gateway.show(initiatedMessage("report"));
    const bubble = page.locator('[data-test-class="assistant-bubble"]');
    await bubble.getByText("오늘 아침 소식을 정리했어요. 자세한 내용은 문서로 드릴게요.", { exact: true }).waitFor();
    assert.equal(await page.locator('[data-test-class~="message"][data-test-class~="user"]').count(), 0);
    assert.equal(await bubble.count(), 1, "report has only a Butler bubble");
    await page.locator('[data-test-class="message-artifact-list"]').waitFor();
    assert.equal(await page.locator('[data-test-class="assistant-terminal-status-row"]').count(), 0);
    assert.equal(await page.locator('[data-test-class~="assistant-footer"] time').count(), 1);
    await capture(page, page.locator('[data-test-class~="message"][data-test-class~="assistant"]'), "schedule-report", "예약 작업 보고와 첨부 문서", language, theme, width);
    await delegatedReport(page, gateway);
    await capture(page, page.locator('[data-test-class~="message"][data-test-class~="assistant"]'), "schedule-delegated", "Steward에게 맡긴 예약 작업 실행 중", language, theme, width);
    await gateway.show(initiatedMessage("pause"));
    const pause = page.locator('[data-test-class="initiated-pause"]');
    await pause.waitFor();
    await capture(page, pause, "pause-pending", "보고를 계속 받을지 묻는 예약 작업", language, theme, width);
    await pauseDecisions(page, gateway, (region, name, caption) => width === 1440 && theme === "light"
      ? captureDecision(region, name, caption) : Promise.resolve());
    if (width === 1440 && theme === "light") await composing(page, gateway.requests);
    await unreadAndNotifications(page, gateway, language, theme, width);
    await gateway.approval();
    const approval = page.locator('[data-test-class="composer-authority-decision"]');
    await page.getByText("평일 오전 7:50", { exact: true }).waitFor();
    await capture(page, approval, "approval-weekdays", "평일 예약 작업을 만드는 승인 카드", language, theme, width);
    if (width === 1440 && theme === "light") {
      await gateway.approval("daily");
      await page.getByText("매일 오전 7:50", { exact: true }).waitFor();
    }
    if (width === 1440 && theme === "light") await briefingScene(page, gateway, captureDecision);
    assert.deepEqual(errors, []);
    await page.close(); cells++;
  }
  if (output) writeFileSync(join(output, "captions.txt"), captions.join("\n") + "\n");
  console.log(JSON.stringify({ result: "PASS", cells, captures: captions.filter(line => !line.startsWith("##")).length, modelCalls: 0, conditions: "Headless Chromium; 2x scale; stub gateway; no Mac display dependency" }));
} finally { await browser.close(); }

async function briefingScene(page: Page, gateway: Awaited<ReturnType<typeof installInitiatedGateway>>,
  captureScene: (region: Locator, name: string, caption: string) => Promise<void>) {
  const copy = getAppCopy("ko-KR");
  const { report: labels } = copy.conversation;
  const question = sessionQuestion("other");
  const source = { ...initiatedMessage("report"), id: "briefing-source", chat_id: "other",
    text: "검토 범위를 정해야 합니다.", question_summary: question.questions.questions, artifacts: [], initiated: undefined };
  const summary = "오늘 확인해야 할 항목을 정리했습니다.";
  const text = "복사할 브리핑 원문입니다.";
  const ref = { session_id: "other", message_id: source.id };
  const { block, message } = briefingReport(summary, text, ref, question.request_ref);
  let answered = false;
  await page.route("**/session-view?*", route => {
    if (new URL(route.request().url()).searchParams.get("session_id") !== "other") return route.fallback();
    return route.fulfill({ json: { protocol_version: "butler.app.v1", data: { ...session([source], "other"), pending_questions: answered ? [] : [question] } } });
  });
  await page.route("**/sessions/other/pending-asks", route => {
    const asks = answered ? [] : [{ ask_id: question.request_ref, kind: "question", session_id: "other",
      source_session_id: "other", source_turn_id: question.source_turn_id, source_message_id: source.id,
      title: "검토 범위", state: "open", deferred: false, blocking: true, actions: ["answer"] }];
    return route.fulfill({ json: { protocol_version: "butler.app.v1", data: { session_id: "other", asks, open_count: asks.length } } });
  });
  await page.route(`**/authority-requests/${question.request_ref}/answer?*`, async route => {
    assert.equal(route.request().postDataJSON().status, "answered");
    answered = true;
    await route.fulfill({ json: { protocol_version: "butler.app.v1", data: { request_ref: question.request_ref, decision: "modified", scheduled: true } } });
    await gateway.emit("pending_asks.changed", { session_id: "other", ask_id: question.request_ref, kind: "question", state: "answered", open_count: 0 });
  });
  await gateway.show(message);
  const list = page.locator('[data-slot="record-list"]');
  await list.waitFor();
  assert.deepEqual(await list.getByRole("heading").allTextContents(), block.groups.map(group => group.title));
  for (const item of block.groups.flatMap(group => group.items)) await list.getByText(item.title, { exact: true }).waitFor();
  assert.equal(await page.getByText(summary, { exact: true }).count(), 1);
  assert.equal(await page.getByText(text, { exact: true }).count(), 0);
  await captureScene(list, "briefing", "브리핑 항목과 결정");
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await list.locator("xpath=ancestor::article").hover();
  await page.getByRole("button", { name: copy.interfacePanels.copyResponse, exact: true }).click();
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), text);
  await list.getByRole("button", { name: labels.answer, exact: true }).click();
  await page.locator('[data-test-class="assistant-question-summary"]').getByText(question.questions.questions[0].title, { exact: true }).waitFor();
  await page.locator('[data-slot="composer-question-panel"]').getByRole("radio", { name: /전체$/u }).click();
  await page.locator('[data-slot="composer-question-panel"]').waitFor({ state: "hidden" });
  await showSidebar(page);
  await page.locator('[data-test-class="app-sidebar"] [data-test-class="tree-row"][aria-label="대화"]').click();
  const decisions = list.getByRole("region", { name: "결정할 일" });
  await decisions.getByText(labels.done, { exact: true }).waitFor();
  assert.equal(await decisions.getByRole("button", { name: labels.answer, exact: true }).count(), 0);
  await list.getByRole("button", { name: labels.choose, exact: true }).click();
  await page.locator('[data-settings-section-id="briefing"] [data-setting-id="briefing-place"]').getByText("지역", { exact: true }).waitFor();
}

function briefingReport(summary: string, text: string, ref: { session_id: string; message_id: string }, askId: string) {
  const block: ReportBlockView = { type: "report", summary, groups: [
    { key: "today", title: "오늘", items: [
      { id: "weather", kind: "weather", title: "맑음", condition: "clear" },
      { id: "holiday", kind: "holiday", title: "공휴일" },
      { id: "special-day", kind: "special_day", title: "생일", ref },
      { id: "place", kind: "place", title: "지역 미설정" },
    ] },
    { key: "decide", title: "결정할 일", items: [
      { id: "approval", kind: "approval", title: "승인 대기" },
      { id: "question", kind: "question", title: "검토 범위", ref: { ...ref, ask_id: askId, ask_session_id: "other" } },
      { id: "proposal", kind: "proposal", title: "새 제안" },
    ] },
    { key: "chats", title: "대화", items: [{ id: "chat", kind: "session", title: "회의 준비", ref }] },
    { key: "epics", title: "계획", items: [{ id: "epic", kind: "epic", title: "출시 준비", progress: { value: 1, max: 3 } }] },
    { key: "schedules", title: "예약 작업", items: [{ id: "schedule", kind: "automation", title: "아침 소식" }] },
    { key: "mail", title: "메일", items: [{ id: "mail", kind: "mail", title: "회의 안내" }] },
  ] };
  const message: MessageRecord = { ...initiatedMessage("report"), id: "briefing", text, initiated: undefined, artifacts: [],
    answer_blocks: [{ call_id: "briefing", set_ids: ["briefing"], spec: { v: 2, blocks: [block] } }] as unknown as MessageRecord["answer_blocks"] };
  return { block, message };
}

async function delegatedReport(page: Page, gateway: Awaited<ReturnType<typeof installInitiatedGateway>>) {
  // A delegated schedule run: its request stays off 대화, so the Steward card is the turn's only body.
  const child = structuredClone(HARNESS_SS03_SUMMARY.steward_children![0]!);
  child.relation = { ...child.relation, parent_session_id: "general", parent_turn_id: "schedule-turn", anchor_message_id: "schedule-request" };
  const report = { ...initiatedMessage("report"), id: "delegated-report", text: "", artifacts: [], turn_id: "schedule-turn" };
  await gateway.showView({ ...session([report]), steward_children: [child] });
  const card = page.locator('[data-test-class~="steward-parent-progress-card"]');
  await card.waitFor();
  assert.equal(await card.count(), 1);
  assert.equal(await page.locator('[data-test-class~="message"][data-test-class~="user"]').count(), 0);
}

/** The caption above each kind of reply Butler started. */
async function replyCaptions(page: Page, gateway: Awaited<ReturnType<typeof installInitiatedGateway>>, language: "ko" | "en", width: number) {
  const copy = getAppCopy(language === "ko" ? "ko-KR" : "en-US");
  const { command, schedule, suggestion, work } = copy.conversation.initiated.triggers;
  const more = (count: number) => copy.interfaceTemplates.more("", count).trim();
  const routed = initiatedMessage("routed").initiated!;
  const answered = (state: "accepted" | "declined") => {
    const origin = initiatedMessage("routed").initiated!;
    if (origin.panel?.kind === "pattern_proposal") origin.panel.candidates[0]!.state = state;
    return origin;
  };
  const long = `<b>긴 이름</b>\n${"가".repeat(200)}`;
  const cases: [NonNullable<ReturnType<typeof initiatedMessage>["initiated"]>, string[]][] = [
    [{ kind: "command_event", quiet: false, title: "앱 빌드", count: 3 }, [`${command} · 앱 빌드`, more(2)]],
    [{ kind: "command_event", quiet: false, title: null, count: 1 }, [command]],
    [{ kind: "schedule_report", quiet: false, automation_title: "아침 소식" }, [`${schedule} · 아침 소식`]],
    [{ kind: "pattern_proposal", quiet: false, panel: proposal }, [suggestion]],
    [routed, [`${suggestion} · 사슴벌레 근황`]],
    [answered("accepted"), [suggestion]],
    [answered("declined"), [suggestion]],
    [{ kind: "pattern_start", quiet: false, title: "주간 보고" }, [`${suggestion} · 주간 보고`]],
    [{ kind: "pattern_run", quiet: false, title: "주간 보고" }, [`${suggestion} · 주간 보고`]],
    [{ kind: "connector_event", quiet: false, label: "Mail", title: "회의 안내", count: 2 }, [`Mail · 회의 안내`, more(1)]],
    [{ kind: "work_result", quiet: false, work_title: "자료 조사" }, [work]],
    [{ kind: "canon_step", quiet: false, plan_title: "출시", epic_title: "점검" }, [copy.canon.queue.step("출시", "점검")]],
    [{ kind: "canon_step", quiet: false, epic_title: "점검" }, [copy.canon.queue.stepEpic("점검")]],
    ...["approval_needed", "work_failed", "schedule_pause", "canon_hold", "canon_take_here", "command_limit", "unknown_kind"]
      .map(kind => [{ kind, quiet: false }, []] as [{ kind: string; quiet: boolean }, string[]]),
    [{ kind: "unknown_kind", quiet: false, label: "새 알림" }, ["새 알림"]],
    [{ kind: "command_event", quiet: false, title: long, count: 3 }, [`${command} · ${long}`, more(2)]],
  ];
  const caption = page.locator('[data-test-class="initiated-caption"]');
  for (const [index, [initiated, expected]] of cases.entries()) {
    await gateway.show({ ...initiatedMessage("report"), id: `caption-${index}`, artifacts: [], initiated });
    await page.locator('[data-test-class~="message"][data-test-class~="assistant"]').waitFor();
    if (expected.length) await caption.waitFor();
    assert.deepEqual(await caption.locator(":scope > *").allTextContents(), expected, `${initiated.kind} ${index}`);
  }
  if (width !== 390) return;
  const fit = await caption.evaluate(node => {
    const text = node.firstElementChild!;
    return { lines: text.getBoundingClientRect().height / parseFloat(getComputedStyle(text).lineHeight), elements: text.childElementCount,
      right: node.lastElementChild!.getBoundingClientRect().right, page: document.documentElement.scrollWidth };
  });
  assert(fit.lines < 1.5, "a long name stays on one line");
  assert.equal(fit.elements, 0, "a name is plain text");
  assert(fit.right <= width && fit.page <= width, JSON.stringify(fit));
}

/** Only the reply that retries a failure settles it; the user's next message still does. */
async function retriedFailures(page: Page, gateway: Awaited<ReturnType<typeof installInitiatedGateway>>) {
  const copy = getAppCopy("en-US");
  const notice = page.getByRole("region", { name: copy.conversation.failure.regionLabel });
  const retry = notice.getByRole("button", { name: copy.conversation.failure.retry, exact: true });
  const caption = page.locator('[data-test-class="initiated-caption"]');
  const reply = (id: string, text: string, initiated: MessageRecord["initiated"], cursor: number): MessageRecord =>
    ({ id, chat_id: "general", turn_id: `turn-${id}`, role: "assistant", status: "delivered", cursor, created_at: "2026-10-26T23:00:00Z", text, initiated });
  const news = reply("news", "Scheduled news.", { kind: "schedule_report", quiet: false, automation_title: "Morning news" }, 3);
  const spent: MessageRecord = { ...failedReply("spent", { kind: "command_event", quiet: false, count: 1 }), retryable: false, retry_mode: undefined };
  await gateway.showView(session([spent, news]));
  await page.getByText("Scheduled news.", { exact: true }).waitFor();
  assert.equal(await notice.count(), 1, "an unrelated reply leaves a failure that was never retryable");
  for (const initiated of [
    { kind: "command_event", quiet: false, title: "App build", count: 1 },
    { kind: "schedule_report", quiet: false, automation_id: "schedule-1", automation_title: "Morning news" },
  ] satisfies MessageRecord["initiated"][]) {
    const { command, schedule } = copy.conversation.initiated.triggers;
    const line = initiated.kind === "command_event" ? `${command} · App build` : `${schedule} · Morning news`;
    const failed = failedReply(initiated.kind, initiated);
    const unrelated = reply(`${initiated.kind}-unrelated`, "Unrelated news.", undefined, 2);
    await gateway.showView(session([failed, unrelated]));
    await page.getByText("Unrelated news.", { exact: true }).waitFor();
    assert.equal(await notice.count(), 1, "an unrelated reply leaves the notice");
    assert.equal(await retry.count(), 1, "and its Retry");
    // The failed record stays as cached: it still says it can be retried.
    const fresh = { ...reply(`${initiated.kind}-fresh`, "Retried.", initiated, 3), retries_turn_id: failed.turn_id };
    await gateway.emit("message.created", { session_id: "general", message: fresh });
    const settled = async () => {
      await page.getByText("Retried.", { exact: true }).waitFor();
      await page.getByText("Unrelated news.", { exact: true }).waitFor();
      assert.equal(await notice.count(), 0, `${initiated.kind}: the retried failure is gone`);
      assert.deepEqual(await caption.allTextContents(), [line, line], `${initiated.kind}: both rows keep their captions`);
    };
    await settled();
    await gateway.showView(session([failed, unrelated, fresh]));
    await settled();
  }
  await gateway.showView(session([
    { id: "asked", chat_id: "general", turn_id: "turn-own", role: "user", status: "delivered", cursor: 1, created_at: "2026-10-26T23:00:00Z", text: "Summarize." },
    { ...failedReply("own"), cursor: 2, retryable: false, retry_mode: undefined },
    news,
  ]));
  await page.getByText("Scheduled news.", { exact: true }).waitFor();
  assert.equal(await notice.count(), 1, "the user's own failure keeps its notice");
}

async function composing(page: Page, requests: { path: string; at: number }[]) {
  const editor = page.locator('[contenteditable="true"]').first();
  await editor.fill("아침");
  await page.waitForFunction(() => document.querySelector('[contenteditable="true"]')?.textContent === "아침");
  await editor.pressSequentially(" 소식", { delay: 100 });
  await page.waitForTimeout(4200);
  const leases = () => requests.filter(request => request.path === "/sessions/general/composing");
  assert.equal(leases().length, 1, "idle draft does not renew the lease");
  await editor.pressSequentially(" 정리", { delay: 100 });
  await page.waitForTimeout(100);
  assert.equal(leases().length, 2);
  assert(leases()[1].at - leases()[0].at >= 4000, "typing renews no more than once per four seconds");
  await editor.fill("");
  await page.waitForTimeout(4100);
  assert.equal(leases().length, 2, "empty/idle composer never posts");
  console.log(JSON.stringify({ composingPosts: 2, minimumSpacingMs: leases()[1].at - leases()[0].at, idlePosts: 0 }));
}

async function showSidebar(page: Page) {
  const sidebar = page.locator('[data-test-class="app-sidebar"]');
  if (await sidebar.getAttribute("data-collapsed") === "true") await page.getByRole("button", { name: "사이드바 보기", exact: true }).click();
}
async function unreadAndNotifications(page: Page, gateway: Awaited<ReturnType<typeof installInitiatedGateway>>, language: "ko", theme: string, width: number) {
  await showSidebar(page);
  await page.getByRole("button", { name: "다른 대화", exact: true }).click();
  const before = await page.evaluate(() => (window as unknown as { __notifications: unknown[] }).__notifications.length);
  const report = initiatedMessage("report"); report.created_at = "2026-10-26T21:00:00Z";
  await gateway.arrive(report);
  await showSidebar(page);
  await page.mouse.move(width - 1, 959);
  const row = page.locator('[data-test-class="app-sidebar"] [data-test-class="tree-row"][aria-label="대화"]');
  await row.locator('[data-slot="unread-dot"]').waitFor();
  await page.waitForFunction(count => (window as unknown as { __notifications: unknown[] }).__notifications.length === count + 1, before);
  const quiet = { ...report, id: "quiet-report", quiet: true, initiated: { ...report.initiated!, quiet: true } };
  await gateway.arrive(quiet);
  // A response to the following event establishes that the event callback has run.
  await page.waitForResponse(response => response.url().endsWith("/navigation"));
  assert.equal(await page.evaluate(() => (window as unknown as { __notifications: unknown[] }).__notifications.length), before + 1);
  await capture(page, row, "chats-unread", "다른 대화를 보는 동안 도착한 보고 · 대화 읽지 않음", language, theme, width);
  const read = page.waitForRequest(request => request.url().endsWith("/sessions/general/read") && request.method() === "POST");
  await row.click();
  await read;
  await showSidebar(page);
  await page.mouse.move(width - 1, 959);
  assert.equal(await row.locator('[data-slot="unread-dot"]').count(), 0);
  if (width === 390) await page.locator('[data-slot="button"][aria-label="사이드바 숨기기"]').click();
}

async function capture(page: Page, region: Locator, name: string, caption: string, language: string, theme: string, width: number) {
  if (!output) return;
  await page.evaluate(() => { (document.activeElement as HTMLElement)?.blur(); return document.fonts.ready; });
  await page.waitForFunction(() => document.getAnimations().every(animation => animation.timeline !== document.timeline || animation.effect?.getTiming().iterations === Infinity || animation.playState !== "running"));
  const targets = name === "schedule-report" ? page.locator('[data-test-class="assistant-bubble"], [data-test-class="message-artifact-list"], [data-test-class~="assistant-footer"] time') : region;
  const boxes = await targets.evaluateAll(nodes => nodes.map(node => { const r = node.getBoundingClientRect(); return { x: r.x, y: r.y, right: r.right, bottom: r.bottom }; }));
  assert(boxes.length, `capture region ${name} exists`);
  if (name.startsWith("proposal-") || name.startsWith("pause-")) {
    const bubble = await region.first().evaluate(node => {
      const r = node.closest('[data-test-class="message-body"]')!.querySelector('[data-test-class="assistant-bubble"]')!.getBoundingClientRect();
      return { x: r.x, y: r.y, right: r.right, bottom: r.bottom };
    });
    boxes.push(bubble);
  }
  if (!smokeCapture) return;
  const x = Math.max(0, Math.min(...boxes.map(box => box.x)) - 12), y = Math.max(0, Math.min(...boxes.map(box => box.y)) - 12);
  const right = Math.min(width, Math.max(...boxes.map(box => box.right)) + 12), bottom = Math.min(960, Math.max(...boxes.map(box => box.bottom)) + 12);
  const filename = `${name}-${language}-${theme}-${width}.jpg`;
  // CSS crop is <=800px on the longest side, producing <=1600px at 2x.
  await page.screenshot({ path: join(output, filename), type: "jpeg", quality: 80, animations: "disabled",
    clip: { x, y, width: Math.min(800, right - x), height: Math.min(800, bottom - y) } });
  const section = `## ${language} · ${theme} · ${width}`;
  if (!captions.includes(section)) captions.push(section);
  captions.push(`${filename}\t${caption}`);
}
