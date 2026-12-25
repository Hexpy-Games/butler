import { strict as assert } from "node:assert";
import type { Page, Request } from "playwright";
import { closeCanonAside } from "./canon-board-aside.ts";
import { selectBoardPlan } from "./canon-board-selector.ts";
import type { NativeAppServerHandle } from "./native-app-server.ts";
import type { CanonOverview, EpicDetail, PlanDetail } from "../../packages/butler-protocol/src/canon-contracts.ts";
const post = (body: unknown): RequestInit => ({ method: "POST", body: JSON.stringify(body) });
const patch = (body: unknown): RequestInit => ({ method: "PATCH", body: JSON.stringify(body) });
export async function verifyFinishedPlans(page: Page, server: NativeAppServerHandle, projectId: string): Promise<string> {
  const prefix = `/projects/${projectId}/canon`;
  for (let index = 1; index <= 6; index++) {
    const plan = await server.api<PlanDetail>(`${prefix}/plans`, post({ title: `지난 계획 ${index}` }));
    await server.api(`/canon/plans/${plan.id}`, patch({ expected_revision: plan.revision, status: "closed" }));
  }
  const plan = await server.api<PlanDetail>(`${prefix}/plans`, post({ title: "끝낸 계획" }));
  const epic = await server.api<EpicDetail>(`${prefix}/epics`, post({ title: "숨은 과제", description: "낙타가 나오는 설명", plan_id: plan.id }));
  await server.api(`/canon/epics/${epic.id}`, patch({ expected_revision: epic.revision, status: "done" }));
  await page.locator('[data-test-class="canon-board"]').getByRole("button", { name: "계획", exact: true }).click();
  const chooser = page.locator('[data-slot="filtered-select-popover"][aria-label="계획"]');
  const finished = chooser.locator("section").filter({ hasText: "완료됨" });
  await finished.getByRole("button", { name: "끝낸 계획", exact: true }).waitFor();
  const items = finished.locator('[data-slot="filtered-select-item"]');
  assert.equal(await items.count(), 6);
  await finished.getByRole("button", { name: "더 보기", exact: true }).click();
  assert.equal(await items.count(), 8);
  assert(await finished.getByRole("button", { name: "접기", exact: true }).evaluate(element => element === document.activeElement),
    "The fold row keeps keyboard focus");
  await chooser.getByPlaceholder("계획 검색", { exact: true }).fill("지난");
  assert.equal(await items.count(), 6);
  assert.equal(await finished.getByRole("button", { name: /^(더 보기|접기)$/ }).count(), 0);
  await page.keyboard.press("Escape");
  await chooser.waitFor({ state: "hidden" });
  return plan.id;
}
export async function verifyBoardSearch(page: Page, server: NativeAppServerHandle, projectId: string, finishedPlanId: string): Promise<void> {
  await server.api(`/projects/${projectId}/canon/tags`, post({ name: "검색 태그", color: "blue" }));
  await selectBoardPlan(page, "프리뷰 14");
  const board = page.locator('[data-test-class="canon-board"]');
  await board.getByRole("combobox", { name: "태그 필터", exact: true }).click();
  await page.locator('[data-slot="filtered-select-popover"]').getByRole("button", { name: "검색 태그", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => !document.querySelector('[data-test-class="canon-board"] [data-kanban-item]'));
  const lanes = await board.locator("[data-canon-lane]").allInnerTexts();
  const requests: string[] = [];
  const record = (request: Request) => { if (/\/canon(\/|$)/.test(new URL(request.url()).pathname)) requests.push(request.url()); };
  page.on("request", record);
  const button = board.getByRole("button", { name: "과제 검색", exact: true });
  await button.click();
  const popover = page.locator('[data-slot="filtered-select-popover"][aria-label="과제 검색"]');
  const input = popover.getByPlaceholder("과제 검색", { exact: true });
  await popover.waitFor();
  assert(await input.evaluate(element => element === document.activeElement), "Search input has focus");
  await page.keyboard.type("없는 낱말");
  await popover.getByText("검색 결과 없음", { exact: true }).waitFor();
  const height = (await popover.boundingBox())!.height;
  await popover.getByRole("button", { name: "검색 지우기", exact: true }).click();
  await input.pressSequentially("낙타 설명");
  const titles = popover.locator('[data-slot="filtered-select-group-title"]');
  assert.deepEqual(await titles.allTextContents(), ["설명"]);
  assert.equal(await popover.locator('[data-slot="filtered-select-item"]').count(), 1);
  assert.equal(await popover.getByRole("button", { name: "숨은 과제 끝낸 계획", exact: true }).count(), 1, "A result names its task, then its plan");
  assert.equal((await popover.boundingBox())!.height, height, "Results keep the popover height");
  assert.deepEqual(await board.locator("[data-canon-lane]").allInnerTexts(), lanes, "Searching leaves the lanes as they are");
  assert.equal(requests.length, 0, "Searching reads nothing from the server");
  page.off("request", record);
  await page.keyboard.press("Escape");
  await popover.waitFor({ state: "hidden" });
  assert(await button.evaluate(element => element === document.activeElement), "Escape returns focus to the search button");
  await page.keyboard.press("Enter");
  await popover.waitFor();
  assert.equal(await input.inputValue(), "");
  // A composition set through the browser protocol, not a real IME.
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: "숨은", selectionStart: 2, selectionEnd: 2 });
  await titles.filter({ hasText: "제목" }).waitFor();
  assert.deepEqual(await titles.allTextContents(), ["제목"]);
  await page.keyboard.press("Enter");
  assert(await popover.isVisible(), "Enter during a composition keeps the search open");
  assert.equal(await input.inputValue(), "숨은");
  assert.equal(await page.locator('[data-test-class="canon-epic-detail"]').count(), 0);
  await cdp.send("Input.insertText", { text: "숨은" });
  assert.equal(await input.inputValue(), "숨은");
  await cdp.detach();
  await page.keyboard.press("Enter");
  await page.locator('[data-test-class="canon-epic-detail"]').getByRole("heading", { name: "숨은 과제", exact: true }).waitFor();
  await page.locator(`[data-plan-id="${finishedPlanId}"]`).waitFor();
  await cardInView(page, "숨은 과제");
  // A right-hand lane of the plan already on screen, in a short window.
  await closeCanonAside(page);
  await selectBoardPlan(page, "프리뷰 14");
  await page.setViewportSize({ width: page.viewportSize()!.width, height: 600 });
  await page.locator('[data-test-class="canon-plan-lanes"]').evaluate(element => { element.scrollLeft = 0; });
  await chooseTask(page, "크레이트 분리");
  await cardInView(page, "크레이트 분리");
  if (page.viewportSize()!.width !== 390) await verifyOpenTaskAgain(page, server, projectId, finishedPlanId);
}
async function chooseTask(page: Page, title: string): Promise<void> {
  await page.locator('[data-test-class="canon-board"]').getByRole("button", { name: "과제 검색", exact: true }).click();
  await page.locator('[data-slot="filtered-select-popover"][aria-label="과제 검색"]').waitFor();
  await page.keyboard.type(title);
  await page.keyboard.press("Enter");
  await page.locator('[data-test-class="canon-epic-detail"]').getByRole("heading", { name: title, exact: true }).waitFor();
}
async function verifyOpenTaskAgain(page: Page, server: NativeAppServerHandle, projectId: string, finishedPlanId: string): Promise<void> {
  const title = "크레이트 분리";
  await page.locator('[data-test-class="canon-plan-lanes"]').evaluate(element => { element.scrollLeft = 0; });
  await chooseTask(page, title);
  await cardInView(page, title);
  const canon = await server.api<CanonOverview>(`/projects/${projectId}/canon`);
  const epic = canon.plans.flatMap(plan => plan.works).find(epic => epic.title === title)!;
  await server.api(`/canon/epics/${epic.id}`, patch({ expected_revision: epic.revision, plan_id: finishedPlanId }));
  await page.locator('[data-test-class="canon-plan-lanes"] [data-kanban-item]').filter({ hasText: title }).waitFor({ state: "detached" });
  await chooseTask(page, title);
  await page.locator(`[data-plan-id="${finishedPlanId}"]`).waitFor();
  await cardInView(page, title);
}
async function cardInView(page: Page, title: string): Promise<void> {
  await page.waitForFunction(title => {
    const lanes = document.querySelector('[data-test-class="canon-plan-lanes"]');
    const card = [...document.querySelectorAll("[data-kanban-item]")].find(item => item.textContent?.includes(title));
    if (!lanes || !card) return false;
    const box = card.getBoundingClientRect(), outer = lanes.getBoundingClientRect();
    const composer = document.querySelector('[data-test-class~="composer-wrap"]');
    return box.left >= Math.max(0, outer.left) - 1 && box.right <= Math.min(innerWidth, outer.right) + 1 && box.top >= -1 && box.bottom <= innerHeight + 1
      && (!composer || box.bottom <= composer.getBoundingClientRect().top + 1);
  }, title);
}
