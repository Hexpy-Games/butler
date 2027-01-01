import { strict as assert } from "node:assert";
import type { Locator, Page } from "playwright";
import { getAppCopy } from "../../packages/butler-i18n/src";
import { initiatedMessage, proposal, type installInitiatedGateway } from "./initiated-fixtures";
import { probeFocusRingFrames } from "./focus-ring-clipping";

type Gateway = Awaited<ReturnType<typeof installInitiatedGateway>>;
export type CaptureDecision = (region: Locator, name: string, caption: string) => Promise<void>;

export async function proposalDecisions(page: Page, gateway: Gateway, language: "ko" | "en", capture: CaptureDecision) {
  const en = language === "en", labels = getAppCopy(en ? "en-US" : "ko-KR").conversation.initiated;
  const panels = page.locator('[data-test-class="initiated-proposal"]');
  const remainingButtons = proposal.candidates.slice(1).reduce((count, candidate) => count + 2 + Number(Boolean(candidate.topic?.trim())), 0);
  const acceptedAction = en ? "Schedule · Daily at 7:50 AM · 환율·미국 증시 정리 · From Oct 28 · In Chats"
    : "예약 작업 · 매일 오전 7:50 · 환율·미국 증시 정리 · 10월 28일부터 · 대화로 받아요";
  const pendingAction = en ? "Schedule · Daily at 7:50 AM · 환율·미국 증시 정리 · From Oct 27 · In Chats"
    : "예약 작업 · 매일 오전 7:50 · 환율·미국 증시 정리 · 10월 27일부터 · 대화로 받아요";
  const acceptedCaption = `${en ? "Created" : "만들었어요"} · ${acceptedAction}`;
  const declinedCaption = `${en ? "Skipped" : "안 만들었어요"} · ${pendingAction}`;
  const decision = page.waitForRequest(request => request.url().endsWith("/memory/pattern-proposals/bundle-1") && request.method() === "POST");
  await panels.first().getByRole("button", { name: labels.soundsGood, exact: true }).click();
  assert.deepEqual((await decision).postDataJSON(), { pattern_id: "pattern-1", decision: "accepted", expected_revision: 7 });
  const accepted = initiatedMessage("proposal", en);
  assert(accepted.initiated?.panel?.kind === "pattern_proposal");
  accepted.initiated.panel.candidates[0] = { ...accepted.initiated.panel.candidates[0], state: "accepted", automation_id: "schedule-1" };
  await gateway.show(accepted);
  const resolution = page.locator('[data-test-class="initiated-resolution"]');
  await checkResolution(page, resolution, acceptedCaption, true);
  assert.equal(await panels.count(), 1, "only the other pending candidate keeps its panel");
  assert.equal(await panels.locator("button").count(), remainingButtons);
  await capture(resolution.or(panels), "proposal-accepted", "예약 작업을 만든 뒤 · 누르면 예약 작업 열기");
  const opened = page.waitForRequest(request => request.url().endsWith("/automations/schedule-1/runs"));
  await resolution.getByRole("button", { name: acceptedCaption, exact: true }).click();
  await opened;
  await page.locator('[data-test-class="automation-detail-view"]').waitFor();
  await page.waitForFunction(() => [...document.querySelectorAll("input")].some(input => input.value === "환율·미국 증시 정리"));
  await gateway.show(initiatedMessage("proposal", en));
  await page.reload();
  await panels.nth(1).waitFor();
  const decline = page.waitForRequest(request => request.url().endsWith("/memory/pattern-proposals/bundle-1") && request.method() === "POST");
  await panels.first().getByRole("button", { name: labels.noThanks, exact: true }).click();
  assert.deepEqual((await decline).postDataJSON(), { pattern_id: "pattern-1", decision: "declined", expected_revision: 7 });
  const declined = initiatedMessage("proposal", en);
  assert(declined.initiated?.panel?.kind === "pattern_proposal"); declined.initiated.panel.candidates[0].state = "declined";
  await gateway.show(declined);
  await checkResolution(page, resolution, declinedCaption, false);
  assert.equal(await panels.count(), 1);
  assert.equal(await panels.locator("button").count(), remainingButtons);
  if (!en) await capture(resolution.or(panels), "proposal-declined", "예약 작업을 만들지 않은 뒤 · 안내 문구");

  await gateway.show(initiatedMessage("proposal", en));
  await page.reload();
  const mute = page.waitForRequest(request => request.url().endsWith("/memory/pattern-proposals/bundle-1") && request.method() === "POST");
  await panels.first().getByRole("button", { name: labels.dontSuggest, exact: true }).click();
  assert.deepEqual((await mute).postDataJSON(), { pattern_id: "pattern-1", decision: "muted", expected_revision: 7 });
  const muted = initiatedMessage("proposal", en);
  assert(muted.initiated?.panel?.kind === "pattern_proposal");
  muted.initiated.panel.candidates[0].state = "muted";
  await gateway.show(muted);
  await checkResolution(page, resolution, labels.mutedTopic("경제 소식"), false);
  await capture(resolution, "proposal-muted", labels.mutedTopic("경제 소식"));
}

export async function routedDecisions(page: Page, gateway: Gateway, capture: CaptureDecision, language: "ko" | "en") {
  const labels = getAppCopy(language === "en" ? "en-US" : "ko-KR").conversation.initiated;
  const routed = initiatedMessage("routed");
  await gateway.show(routed);
  const decision = page.waitForRequest(request => request.url().endsWith("/memory/pattern-proposals/bundle-2") && request.method() === "POST");
  await page.getByRole("button", { name: labels.soundsGood, exact: true }).click();
  assert.deepEqual((await decision).postDataJSON(), { pattern_id: "check-1", decision: "accepted", expected_revision: 7 });

  const title = "사슴벌레 사육";
  routed.text = "‘사슴벌레 사육’에서 대화를 시작했습니다.";
  assert(routed.initiated?.panel?.kind === "pattern_proposal");
  routed.initiated.panel.candidates[0] = { ...routed.initiated.panel.candidates[0], state: "accepted",
    conversation: { session_id: "chat-topic", title } };
  await gateway.show(routed);
  const card = page.locator('[data-test-class="initiated-conversation"]').getByRole("button", { name: labels.openConversation(title), exact: true });
  await card.waitFor();
  const geometry = await card.evaluate(node => {
    const card = node.closest('[data-test-class="initiated-conversation"]')!.getBoundingClientRect();
    const bubble = node.closest('[data-test-class="message-body"]')!.querySelector('[data-test-class="assistant-bubble"]')!.getBoundingClientRect();
    return { left: card.left, bubbleLeft: bubble.left, width: card.width, max: Math.min(440, node.closest("article")!.getBoundingClientRect().width * .9) };
  });
  assert(Math.abs(geometry.left - geometry.bubbleLeft) < 1, "card aligns to Butler's bubble");
  assert(geometry.width <= geometry.max + .5, "card respects bubble cap");
  assert.deepEqual(await probeFocusRingFrames(page, () => card.focus()), []);
  await capture(card, "proposal-routed", routed.text);

  const opened = page.waitForRequest(request => request.url().endsWith("/session-view?session_id=chat-topic"));
  await card.click();
  await opened;
  const chatTitle = page.locator('[data-test-class="titlebar-title"]').and(page.getByText(title, { exact: true }));
  await chatTitle.waitFor();
  await capture(chatTitle, "routed-opened", labels.openConversation(title));
}

export async function pauseDecisions(page: Page, gateway: Gateway, capture: CaptureDecision) {
  const labels = getAppCopy("ko-KR").conversation.initiated;
  const panel = page.locator('[data-test-class="initiated-pause"]');
  const resolution = page.locator('[data-test-class="initiated-resolution"]');
  const action = "예약 작업 · 매일 오전 7:50 · 아침 소식 · 대화로 받아요";
  for (const [accept, state, caption] of [[true, "continued", `계속 받아요 · ${action}`], [false, "stopped", `멈춰 뒀어요 · ${action}`]] as const) {
    if (!accept) await gateway.show(initiatedMessage("pause"));
    await panel.waitFor();
    const request = page.waitForRequest(request => request.url().endsWith("/automations/schedule-1/report-pause"));
    await panel.getByRole("button", { name: accept ? labels.soundsGood : labels.noThanks, exact: true }).click();
    assert.deepEqual((await request).postDataJSON(), { decision: accept ? "continue" : "stop" });
    const resolved = initiatedMessage("pause");
    assert(resolved.initiated?.panel?.kind === "schedule_pause"); resolved.initiated.panel.state = state;
    await gateway.show(resolved);
    await checkResolution(page, resolution, caption, true);
    assert.equal(await panel.count(), 0, "settled pause has no panel or decision buttons");
    if (accept) await capture(resolution, "pause-continued", "보고를 계속 받기로 한 뒤 · 예약 작업 열기");
  }
}

async function checkResolution(page: Page, row: Locator, text: string, interactive: boolean) {
  await row.getByText(text, { exact: true }).waitFor();
  assert.equal(await row.innerText(), text, "one caption contains the complete exact action");
  assert.equal(await row.locator('[data-slot="card"], [data-slot="composer-decision-actions"], button').count(), 0);
  assert.equal(await row.getByRole("button").count(), interactive ? 1 : 0);
  const geometry = await row.evaluate(node => ({ left: node.getBoundingClientRect().left,
    bubbleLeft: node.closest('[data-test-class="message-body"]')!.querySelector('[data-test-class="assistant-bubble"]')!.getBoundingClientRect().left }));
  assert(Math.abs(geometry.left - geometry.bubbleLeft) < 1, "caption aligns to Butler's bubble");
  if (interactive) assert.deepEqual(await probeFocusRingFrames(page, () => row.getByRole("button").focus()), []);
}
