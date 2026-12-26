import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Page } from "playwright";
import { createNativeAppServer, type NativeAppServerHandle } from "../support/native-app-server.ts";
import { launchSmokeBrowser, runSmokeCases } from "../support/smoke-browser.ts";
import { openCanonBoard, seedCanonBoard } from "../support/canon-board-scenarios.ts";
import { selectBoardPlan } from "../support/canon-board-selector.ts";
import { closeCanonAside } from "../support/canon-board-aside.ts";
import type { CanonOverview, EpicDetail, EpicInput } from "../../packages/butler-protocol/src/canon-contracts.ts";

const shots = resolve(process.env.BUTLER_SMOKE_SCREENSHOTS ?? ".tmp/canon-git-smoke");
mkdirSync(shots, { recursive: true });
const cases = captureCells([1440, 390]).flatMap(width => captureCells(["light", "dark"]).map(theme => `${width}-${theme}`));
if (await runSmokeCases(cases, "BUTLER_CANON_GIT_CASE", import.meta.path, { isolate: true })) process.exit(0);
const cell = process.env.BUTLER_CANON_GIT_CASE!;
const [widthText, theme] = cell.split("-");
const width = Number(widthText), before = process.env.BUTLER_SMOKE_BASELINE === "1";
const longBranch = "feat/checkout-flow-redesign-with-saved-payment-methods-and-receipts";
const fieldSelector = '[data-test-class="canon-git-field"]';
const boardSelector = '[data-test-class="canon-board"]';
const detailSelector = '[data-test-class="canon-epic-detail"]';

/** A repository in the project's own folder, with branches in every state the app shows. */
async function seedRepository(server: NativeAppServerHandle, projectId: string) {
  const settings = await server.api<{ default_project_workspace_path: string }>("/settings");
  const { projects } = await server.api<{ projects: Array<{ id: string; safe_path_label: string }> }>("/projects");
  const folder = join(settings.default_project_workspace_path, projects.find(project => project.id === projectId)!.safe_path_label);
  assert(existsSync(folder), "The project has its workspace folder");
  const git = (...args: string[]) => execFileSync("git", ["-c", "init.defaultBranch=main", "-c", "user.name=Smoke",
    "-c", "user.email=smoke@example.invalid", "-c", "commit.gpgsign=false", ...args], { cwd: folder, encoding: "utf8" }).trim();
  const commit = (title: string) => git("commit", "--allow-empty", "-m", title);
  const branch = (name: string, title: string) => { git("checkout", "-b", name, "main"); commit(title); git("checkout", "main"); };
  const merge = (name: string) => git("merge", "--no-ff", "-m", `${name} 병합`, name);
  git("init");
  commit("초기 설정");
  branch("docs/setup", "설치 안내 정리");
  merge("docs/setup");
  branch("feat/cart", "장바구니 화면 추가");
  merge("feat/cart");
  branch("old/search", "예전 검색 방식 시험");
  branch("fix/login", "로그인 오류 수정");
  branch("feat/settings", "설정 화면 정리");
  branch("chore/deps", "의존성 갱신");
  branch(longBranch, "저장한 결제 수단과 영수증을 보여 주는 결제 흐름 개편");
  return { git, merge, head: git("rev-parse", "--short", "HEAD") };
}

async function planEpics(server: NativeAppServerHandle, projectId: string) {
  const canon = await server.api<CanonOverview>(`/projects/${projectId}/canon`);
  return (title: string) => canon.plans[0]!.works.find(epic => epic.title === title)!;
}

async function link(server: NativeAppServerHandle, id: string, input: EpicInput) {
  const { revision } = await server.api<EpicDetail>(`/canon/epics/${id}`);
  await server.api(`/canon/epics/${id}`, { method: "PATCH", body: JSON.stringify({ expected_revision: revision, ...input }) });
}

async function seedLinks(server: NativeAppServerHandle, projectId: string, repository: Awaited<ReturnType<typeof seedRepository>>) {
  const epic = await planEpics(server, projectId);
  await link(server, epic("캐논").id, { branches: ["fix/login", "feat/cart", longBranch], commits: [repository.head] });
  await link(server, epic("작업 큐").id, { branches: ["old/search"] });
  await link(server, epic("문서").id, { branches: ["docs/setup"] });
  await link(server, epic("시각화 블록").id, { commits: [repository.head] });
  repository.git("branch", "-D", "old/search");
}

const openEpic = (page: Page, id: string) => page.locator(boardSelector).locator(`[data-kanban-item="${id}"]`).getByRole("button").first().click();
const mark = (page: Page, id: string, state: string) => page.locator(boardSelector).locator(`[data-kanban-item="${id}"] [data-test-class="canon-git-mark"][data-state="${state}"]`);

async function assertNoOverflow(page: Page) {
  const overflow = await page.locator(detailSelector).evaluate((detail, selector) => {
    const right = detail.getBoundingClientRect().right;
    return [...detail.querySelectorAll(`${selector} *`)].filter(node => node.getBoundingClientRect().right > right + 0.5).length;
  }, fieldSelector);
  assert.equal(overflow, 0, "Branch names stay inside the detail panel");
}

async function captureViews(page: Page, server: NativeAppServerHandle, projectId: string, capture: (view: string) => Promise<unknown>) {
  const epic = await planEpics(server, projectId);
  const id = epic("캐논").id;
  if (!before) {
    await mark(page, id, "working").waitFor();
    await mark(page, epic("작업 큐").id, "missing").waitFor();
    await mark(page, epic("문서").id, "merged").waitFor();
    assert.equal(await page.locator(boardSelector).locator(`[data-kanban-item="${epic("시각화 블록").id}"] [data-test-class="canon-git-mark"]`).count(), 0, "Commits alone add no card mark");
  }
  await capture("board");
  await openEpic(page, id);
  const detail = page.locator(detailSelector);
  await detail.waitFor();
  if (!before) {
    await detail.locator(fieldSelector).getByText("fix/login 작업 중", { exact: true }).waitFor();
    await detail.locator(fieldSelector).getByText("feat/cart 병합됨", { exact: true }).waitFor();
    await assertNoOverflow(page);
  }
  await detail.locator(`${before ? '[data-test-class="canon-tags-field"]' : fieldSelector} > *`).last().scrollIntoViewIfNeeded();
  await capture("detail");
  if (before) return;
  await detail.getByRole("combobox", { name: "Git 연결", exact: true }).click();
  const popover = page.locator('[data-slot="filtered-select-popover"]');
  await popover.getByRole("button", { name: "feat/settings", exact: true }).waitFor();
  await capture("picker");
  await popover.getByRole("textbox", { name: "검색", exact: true }).fill("fix");
  await popover.getByRole("button", { name: "feat/settings", exact: true }).waitFor({ state: "hidden" });
  await capture("picker-search");
  await page.keyboard.press("Escape");
  await popover.waitFor({ state: "hidden" });
  await closeCanonAside(page);
  await mark(page, id, "working").hover();
  const tooltip = page.getByRole("tooltip").filter({ hasText: "fix/login 작업 중" });
  await tooltip.filter({ hasText: "feat/cart 병합됨" }).waitFor();
  await capture("tooltip");
  await page.mouse.move(0, 0);
}

async function verifyFlows(page: Page, server: NativeAppServerHandle, projectId: string, repository: Awaited<ReturnType<typeof seedRepository>>) {
  const epic = await planEpics(server, projectId);
  const id = epic("이미지 도구").id;
  await openEpic(page, id);
  const field = page.locator(detailSelector).locator(fieldSelector);
  const trigger = field.getByRole("combobox", { name: "Git 연결", exact: true });
  const popover = page.locator('[data-slot="filtered-select-popover"]');
  const chip = field.getByText("feat/settings 작업 중", { exact: true });
  await trigger.click();
  await popover.getByRole("button", { name: "feat/settings", exact: true }).click();
  await chip.waitFor();
  await mark(page, id, "working").waitFor();
  await field.locator('[role="combobox"]:not([disabled])').waitFor();
  await popover.getByRole("button", { name: "feat/settings", exact: true }).click();
  await chip.waitFor({ state: "hidden" });
  await mark(page, id, "working").waitFor({ state: "hidden" });
  assert.equal((await server.api<EpicDetail>(`/canon/epics/${id}`)).git, undefined);
  await page.keyboard.press("Escape");
  await closeCanonAside(page);
  await openEpic(page, epic("캐논").id);
  await field.getByText("fix/login 작업 중", { exact: true }).waitFor();
  repository.merge("fix/login");
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await field.getByText("fix/login 병합됨", { exact: true }).waitFor();
  await closeCanonAside(page);
}

const server = await createNativeAppServer({ uiRoot: resolve(process.env.BUTLER_SMOKE_UI_ROOT ?? "packages/butler-app/client/ui/dist") });
let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;
let failure: unknown;
const cleanupErrors: unknown[] = [];
try {
  const { projectId } = await seedCanonBoard(server);
  const repository = await seedRepository(server, projectId);
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "ko", appearance_theme: theme,
    wallpaper: { source: { kind: "none" }, motion: "paused", pauseOnBattery: false } }) });
  browser = await launchSmokeBrowser();
  const context = await browser.newContext({ viewport: { width, height: width === 390 ? 844 : 1050 }, deviceScaleFactor: 2, reducedMotion: "reduce" });
  const page = await context.newPage();
  const errors: string[] = [];
  let gitRequests = 0;
  page.on("pageerror", error => errors.push(error.message));
  page.on("request", request => { if (new URL(request.url()).pathname.includes("/canon/git")) gitRequests++; });
  const capture = async (view: string) => {
    if (!smokeCapture) return;
    await page.locator('[data-sonner-toast] [aria-label="Close toast"]').evaluateAll(buttons => buttons.forEach(button => (button as HTMLElement).click()));
    await page.waitForFunction(() => !document.querySelector("[data-sonner-toast]"));
    await page.screenshot({ path: join(shots, `${before ? "before" : "after"}-${cell}-${view}.png`), animations: "disabled" });
  };
  try {
    await server.signIn(context);
    await page.addInitScript(() => localStorage.setItem("butler:app-ui-state:v1", JSON.stringify({
      schema: "butler.app-ui-state.v1", cached_at: new Date().toISOString(), left_open: true, right_open: false, right_panel_width: 376,
    })));
    await page.goto(server.url, { waitUntil: "load" });
    await openCanonBoard(page);
    await selectBoardPlan(page, "프리뷰 14");
    await page.locator(boardSelector).locator("[data-kanban-item]").first().waitFor();
    assert.equal(gitRequests, 0, "A board without links reads nothing from the repository");
    if (!before) await seedLinks(server, projectId, repository);
    await captureViews(page, server, projectId, capture);
    if (!before && cell === "1440-light") await verifyFlows(page, server, projectId, repository);
    assert.deepEqual(errors, [], "No renderer errors");
    assert.equal(server.stubModelCalls.length, 0);
  } catch (error) {
    console.log("CASE_FAILURE", await page.locator("body").innerText());
    await page.screenshot({ path: join(shots, `${before ? "before" : "after"}-${cell}-failure.png`) });
    throw error;
  } finally {
    try { await page.close(); } catch (error) { cleanupErrors.push(error); }
    try { await context.close(); } catch (error) { cleanupErrors.push(error); }
  }
} catch (error) { failure = error; }
finally {
  const results = await Promise.allSettled([browser?.close(), server.stop()]);
  cleanupErrors.push(...results.flatMap(result => result.status === "rejected" ? [result.reason] : []));
}
if (failure || cleanupErrors.length) throw new AggregateError([...(failure ? [failure] : []), ...cleanupErrors], "Canon git smoke failed");
console.log(JSON.stringify({ result: "PASS", case: cell, stubModelCalls: server.stubModelCalls.length }));
