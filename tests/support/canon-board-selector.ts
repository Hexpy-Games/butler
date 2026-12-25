import { smokeCapture } from "./smoke-capture.ts";
import { closeCanonAside } from "./canon-board-aside.ts";
import { strict as assert } from "node:assert";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "playwright";
import type { NativeAppServerHandle } from "./native-app-server.ts";
import type { CanonOverview } from "../../packages/butler-protocol/src/canon-contracts.ts";
const planChooser = (page: Page) => page.locator('[data-slot="filtered-select-popover"][aria-label="계획"]');
export async function selectBoardPlan(page: Page, title: string) {
  await page.locator('[data-test-class="canon-board"]').getByRole("button", { name: "계획", exact: true }).click();
  await planChooser(page).getByRole("button", { name: title, exact: true }).click();
  await planChooser(page).waitFor({ state: "hidden" });
}
export async function verifyBoardSelector(page: Page, server: NativeAppServerHandle, projectId: string,
  planId: string, name: string, shots: string, reopen: () => Promise<void>) {
  mkdirSync(shots, { recursive: true });
  const board = page.locator('[data-test-class="canon-board"]');
  await board.locator(`[data-plan-id="${planId}"]`).waitFor();
  assert.equal(await board.locator('[data-canon-backlog]').count(), 0, "Default is the nearest due open plan");
  const canon = await server.api<CanonOverview>(`/projects/${projectId}/canon`);
  assert(canon.plans.every(plan => typeof plan.updated_at === "number"), "API supplies real update timestamps");
  if (smokeCapture) await page.screenshot({ path: join(shots, `${name}-closed.png`), animations: "disabled" });
  await board.getByRole("button", { name: "계획", exact: true }).click();
  const chooser = planChooser(page);
  await chooser.waitFor();
  const panel = await chooser.evaluate(element => {
    const rect = (node: Element) => node.getBoundingClientRect();
    const textLeft = (node: Element) => { const range = document.createRange(); range.selectNodeContents(node); return range.getBoundingClientRect().left; };
    const popover = rect(element.closest('[data-slot="popover-content"]')!);
    const input = element.querySelector("input")!, style = getComputedStyle(input), search = rect(input);
    const rows = [...element.querySelectorAll('[data-slot="filtered-select-item"]')], row = rect(rows[0]!), results = rect(element.querySelector('[data-slot="filtered-select-results"]')!);
    const divider = rect(element.querySelector('[data-slot="filtered-select-divider"]')!), title = element.firstElementChild!;
    return { start: search.left - popover.left, end: popover.right - search.right, rowStart: row.left - popover.left, rowEnd: popover.right - row.right,
      titleText: textLeft(title), inputText: search.left + parseFloat(style.borderLeftWidth) + parseFloat(style.paddingLeft),
      rowText: textLeft(rows[0]!.querySelector("span span")!), above: divider.top - search.bottom, below: rect(element.querySelector('[data-slot="filtered-select-group-title"]')!).top - divider.bottom,
      top: rect(title).top - popover.top, bottom: popover.bottom - results.bottom };
  });
  assert([panel.rowStart, panel.end, panel.rowEnd].every(inset => Math.abs(inset - panel.start) < 1),
    `Search and rows share one box edge: ${JSON.stringify(panel)}`);
  assert(Math.abs(panel.titleText - panel.rowText) < 1 && Math.abs(panel.inputText - panel.rowText) < 1,
    `Title, typed text and rows share one text column: ${JSON.stringify(panel)}`);
  assert(Math.abs(panel.above - panel.below) < 1 && panel.above >= 8, `The divider has equal space above and below: ${JSON.stringify(panel)}`);
  assert(Math.abs(panel.top - panel.bottom) < 1, `The panel padding under the results matches the space above the title: ${JSON.stringify(panel)}`);
  assert.equal(await chooser.locator('[data-slot="filtered-select-filters"]').count(), 0, "Plan choices have no empty filter row");
  assert.deepEqual(await chooser.locator('[data-slot="filtered-select-group-title"]').allTextContents(), ["진행 중"]);
  assert.equal(await chooser.locator('[data-slot="filtered-select-item"]').last().innerText(), "백로그");
  if (smokeCapture) await page.screenshot({ path: join(shots, `${name}-open.png`), animations: "disabled" });
  await chooser.getByPlaceholder("계획 검색", { exact: true }).fill("단일");
  assert.deepEqual(await chooser.locator('[data-slot="filtered-select-item"]').allTextContents(), ["단일 과제 계획 | 긴 계획 이름이 패널 끝에서 말줄임표로 잘리는지 확인"]);
  const result = await chooser.locator('[data-slot="filtered-select-item"]').boundingBox();
  const results = await chooser.locator('[data-slot="filtered-select-results"]').boundingBox();
  assert(result && results && result.y >= results.y && result.y + result.height <= results.y + results.height,
    "Filtered result is fully visible without scrolling");
  const popover = await chooser.boundingBox(), composer = await page.locator('[data-test-class~="composer-wrap"]').boundingBox();
  assert(popover && (!composer || popover.y + popover.height <= composer.y), "Selector stays above composer");
  if (smokeCapture) await page.screenshot({ path: join(shots, `${name}-search.png`), animations: "disabled" });
  await chooser.getByPlaceholder("계획 검색", { exact: true }).fill("일치하지 않는 검색");
  assert.equal(await chooser.locator('[data-slot="filtered-select-item"]').count(), 0);
  await chooser.getByText("검색 결과 없음", { exact: true }).waitFor();
  await chooser.getByRole("button", { name: "검색 지우기", exact: true }).click();
  assert.equal(await chooser.locator('[data-slot="filtered-select-item"]').count(), canon.plans.length + 1);
  await page.keyboard.press("Escape");
  for (const option of [...canon.plans, { id: null, title: "백로그" }]) {
    await selectBoardPlan(page, option.title);
    const selected = option.id ? board.locator(`[data-plan-id="${option.id}"]`) : board.locator('[data-canon-backlog]');
    await selected.waitFor();
    assert.equal(await board.locator('[data-plan-id]').count(), option.id ? 1 : 0);
    if (smokeCapture) await page.screenshot({ path: join(shots, `${name}-${option.id ?? "backlog"}.png`), animations: "disabled" });
  }
  await page.reload(); await reopen();
  await board.locator('[data-canon-backlog]').waitFor();
  assert.equal(await board.locator('[data-plan-id]').count(), 0, "Backlog selection persists across reload");
  await selectBoardPlan(page, "단일 과제 계획 | 긴 계획 이름이 패널 끝에서 말줄임표로 잘리는지 확인");
  await page.reload(); await reopen();
  await board.locator(`[data-plan-id="${canon.plans.find(plan => plan.title === "단일 과제 계획 | 긴 계획 이름이 패널 끝에서 말줄임표로 잘리는지 확인")!.id}"]`).waitFor();
  await board.locator('[data-kanban-item]').filter({ hasText: "단일 과제" }).getByRole("button").first().click();
  const aside = page.locator('[data-slot="management-page-aside"]');
  const planSelect = aside.getByRole("combobox", { name: "계획", exact: true });
  await planSelect.waitFor();
  const planLabel = aside.locator('[data-test-class="key-value-label"]').filter({ hasText: /^계획$/ });
  const labelBox = await planLabel.evaluate(element => ({ height: element.getBoundingClientRect().height, line: parseFloat(getComputedStyle(element).lineHeight) }));
  assert(labelBox.height < labelBox.line * 1.5, `Plan label stays on one line: ${JSON.stringify(labelBox)}`);
  const select = await planSelect.boundingBox(), asideBox = await aside.boundingBox();
  assert(select && asideBox && select.x + select.width <= asideBox.x + asideBox.width, "A long plan name stays inside the panel");
  await closeCanonAside(page);
  await page.evaluate(projectId => localStorage.setItem(`butler:canon-plan:${projectId}`, JSON.stringify("missing-plan")), projectId);
  await page.reload(); await reopen();
  await board.locator(`[data-plan-id="${planId}"]`).waitFor();
  assert.equal(await board.locator('[data-canon-backlog]').count(), 0, "Missing saved plan falls back to default");
  assert.equal(await page.evaluate(id => localStorage.getItem(`butler:canon-plan:${id}`), projectId),
    JSON.stringify("missing-plan"), "Fallback never persists an implicit selection");
}
