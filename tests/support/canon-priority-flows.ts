import { strict as assert } from "node:assert";
import type { Page } from "playwright";

/** Priority picker and level settings, on the open detail of the "캐논" task. */
export async function verifyCanonPriority(page: Page): Promise<void> {
  const detail = page.locator('[data-slot="management-page-aside"]');
  const tag = page.locator('[data-test-class="canon-board"] [data-kanban-item]').filter({ hasText: "캐논" }).locator('[data-test-class="canon-priority"]');
  const picker = detail.getByRole("button", { name: /^우선순위, / });
  const menu = page.locator('[data-slot="option-menu"]');
  await picker.focus();
  await page.keyboard.press("Enter");
  await page.locator('[data-slot="option-menu-item"]:focus').waitFor();
  await menu.getByRole("button", { name: /^P1/ }).click();
  await picker.filter({ hasText: "P1" }).waitFor();
  await tag.filter({ hasText: "P1" }).waitFor({ state: "attached" });
  await picker.click();
  await menu.getByRole("button", { name: "우선순위 설정", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "우선순위 설정" });
  await dialog.getByRole("textbox", { name: "P0 이름", exact: true }).fill("긴급");
  await dialog.getByRole("button", { name: "P1 삭제", exact: true }).click();
  await dialog.getByText("과제 1개에서 빠집니다").waitFor();
  await dialog.getByRole("button", { name: "추가", exact: true }).click();
  await dialog.getByRole("button", { name: "P1 삭제", exact: true }).click();
  await dialog.getByRole("button", { name: "저장", exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
  await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label")?.startsWith("우선순위, "));
  await picker.filter({ hasText: "없음" }).waitFor();
  await picker.click();
  await menu.getByRole("button", { name: /긴급/ }).waitFor();
  await page.keyboard.press("Escape");
  await tag.waitFor({ state: "detached" });
  assert.equal(await tag.count(), 0);
}
