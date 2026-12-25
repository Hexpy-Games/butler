import { strict as assert } from "node:assert";
import type { Page } from "playwright";
import type { NativeAppServerHandle } from "./native-app-server.ts";
import type { EpicDetail, PlanDetail } from "../../packages/butler-protocol/src/canon-contracts.ts";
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
