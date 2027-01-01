import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Locator, Page } from "playwright";
import { createNativeAppServer, type NativeAppServerHandle } from "../support/native-app-server.ts";
import { launchSmokeBrowser, runSmokeCases } from "../support/smoke-browser.ts";
import { openCanonBoard, seedCanonBoard } from "../support/canon-board-scenarios.ts";
import { selectBoardPlan } from "../support/canon-board-selector.ts";
import { closeCanonAside } from "../support/canon-board-aside.ts";
import type { CanonGitLink, CanonGitRef, CanonOverview, EpicDetail, EpicInput } from "../../packages/butler-protocol/src/canon-contracts.ts";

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
    // The link button's own clear padding hangs past the edge, so its chevron lines up with the tags.
    return [...detail.querySelectorAll(`${selector} *`)].filter(node => !node.matches("button") && node.getBoundingClientRect().right > right + 0.5).length;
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

const pullRepo = "github.com/acme/shop";
/** What the routed `?remote=1` read says about the PRs shown on one epic. */
const pulls: Array<{ ref: string; state: CanonGitLink["state"]; title: string | null; base: string | null; tag: string }> = [
  { ref: "1", state: "open", title: "결제 화면 다듬기", base: null, tag: "#1 열림" },
  { ref: "2", state: "draft", title: "영수증 초안", base: null, tag: "#2 초안" },
  { ref: "3", state: "merged", title: "결제 수단 저장", base: "release/2.0", tag: "#3 병합됨 → release/2.0" },
  { ref: "4", state: "closed", title: "예전 결제 흐름", base: null, tag: "#4 닫힘" },
  { ref: "5", state: "no_access", title: null, base: null, tag: "#5 접근 불가" },
  { ref: "6", state: "unknown", title: null, base: null, tag: "#6 확인 안 됨" },
];

/** GitHub is played by page routes: the server holds no PR and its setting is only changed by the app. */
async function routePulls(page: Page, projectId: string, epicId: string) {
  let held: { arrive: () => void; released: Promise<void>; off: boolean } | undefined;
  /** Holds the next remote read until released; `off` answers it as if the setting were off. */
  const holdRemote = (off = false) => {
    let arrive = () => {}, release = () => {};
    const arrived = new Promise<void>(resolve => { arrive = resolve; });
    held = { arrive, released: new Promise<void>(resolve => { release = resolve; }), off };
    return { arrived, release };
  };
  const refs: CanonGitRef[] = pulls.map(pull => ({ kind: "pr", repo: pullRepo, ref: pull.ref }));
  const board = `/projects/${projectId}/canon`, epic = `/canon/epics/${epicId}`;
  const reads = [board, epic, `${board}/git`, `${board}/git/candidates`];
  await page.route(url => reads.includes(url.pathname), async route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== "GET") return route.continue();
    const remote = url.searchParams.get("remote") === "1";
    url.searchParams.delete("remote");
    // A fetch from the test lacks the page's origin, which the server requires.
    const response = await route.fetch({ url: url.href, headers: { ...route.request().headers(), origin: url.origin } });
    assert.equal(response.status(), 200, `GET ${url.pathname}`);
    const json = await response.json();
    if (url.pathname.endsWith("/canon/git")) {
      const hold = remote ? held : undefined;
      if (hold) {
        held = undefined;
        hold.arrive();
        await hold.released;
      }
      const enabled: boolean = hold?.off ? false : json.data.hosting.enabled;
      const answered = remote && !hold?.off;
      json.data.links.push(...pulls.map(pull => ({ epic_id: epicId, kind: "pr", repo: pullRepo, ref: pull.ref,
        title: answered ? pull.title : null, state: answered ? pull.state : enabled ? null : "unknown",
        pull: answered && pull.title ? { number: Number(pull.ref), repo: pullRepo, base: pull.base } : null })));
      json.data.hosting = { enabled, ask: enabled, problem: answered ? "signed_out" : null };
    } else if (url.pathname.endsWith("/canon/git/candidates")) {
      if (remote) json.data = { pulls: [{ repo: pullRepo, ref: "7", title: "장바구니 정리" }], problem: null };
    } else {
      const cards = json.data.plans ? [...json.data.backlog, ...json.data.plans.flatMap((plan: { works: EpicDetail[] }) => plan.works)] : [json.data];
      for (const card of cards) if (card?.id === epicId) card.git = refs;
    }
    await route.fulfill({ response, json });
  });
  return holdRemote;
}

async function tabTo(page: Page, target: Locator) {
  for (let presses = 0; presses < 60; presses++) {
    if (await target.evaluate(node => node === document.activeElement)) return;
    await page.keyboard.press("Tab");
  }
  assert.fail("Tab never reaches the control");
}

async function hoverTag(page: Page, field: Locator, tag: string, tooltip: string) {
  await field.getByText(tag, { exact: true }).hover();
  await page.getByRole("tooltip").filter({ hasText: tooltip }).waitFor();
  await page.mouse.move(0, 0);
}

async function verifyPullPicker(page: Page, popover: Locator, capture: (view: string) => Promise<unknown>) {
  // The only textbox; its accessible name takes in the clear button once text is typed.
  const search = popover.getByRole("textbox");
  const toggle = popover.getByRole("switch", { name: "GitHub 상태", exact: true });
  await popover.getByRole("button", { name: "#7 장바구니 정리", exact: true }).waitFor();
  await popover.getByText("PR", { exact: true }).waitFor();
  await popover.getByText("로그인 필요", { exact: true }).waitFor();
  await capture("github-picker");
  // #1 is linked but no candidate of origin: a bare number still offers origin's PR.
  await search.fill("#1");
  await popover.getByRole("button", { name: "#1 결제 화면 다듬기", exact: true }).waitFor();
  await popover.getByRole("button", { name: "PR #1", exact: true }).waitFor();
  await search.fill("#42");
  await popover.getByRole("button", { name: "PR #42", exact: true }).waitFor();
  await toggle.waitFor();
  await search.fill("https://github.com/acme/shop/pull/43/files");
  await popover.getByRole("button", { name: "PR #43 acme/shop", exact: true }).waitFor();
  await tabTo(page, toggle);
  await page.keyboard.press("Space");
  await popover.locator('[role="switch"][aria-checked="false"]').waitFor();
  await popover.getByText("로그인 필요", { exact: true }).waitFor({ state: "hidden" });
  await popover.getByRole("button", { name: "PR #43 acme/shop", exact: true }).hover();
  await page.getByRole("tooltip").filter({ hasText: "GitHub 상태를 켜면 연결할 수 있습니다" }).waitFor();
  await search.fill("");
  await popover.getByRole("button", { name: "#7 장바구니 정리", exact: true }).waitFor({ state: "hidden" });
}

async function verifyPulls(page: Page, server: NativeAppServerHandle, projectId: string,
  repository: Awaited<ReturnType<typeof seedRepository>>, capture: (view: string) => Promise<unknown>) {
  const id = (await planEpics(server, projectId))("이미지 도구").id;
  repository.git("remote", "add", "origin", "https://github.com/acme/shop.git");
  const holdRemote = await routePulls(page, projectId, id);
  const first = holdRemote();
  await page.reload({ waitUntil: "load" });
  await openCanonBoard(page);
  await selectBoardPlan(page, "프리뷰 14");
  await openEpic(page, id);
  const field = page.locator(detailSelector).locator(fieldSelector);
  const popover = page.locator('[data-slot="filtered-select-popover"]');
  const trigger = field.getByRole("combobox", { name: "Git 연결", exact: true });
  await field.getByText("#1 확인 안 됨", { exact: true }).waitFor();
  await trigger.click();
  const toggle = popover.getByRole("switch", { name: "GitHub 상태", exact: true });
  await tabTo(page, toggle);
  await page.keyboard.press("Space");
  await popover.locator('[role="switch"][aria-checked="true"]').waitFor();
  assert.equal((await server.api<{ github_status_enabled: boolean }>("/settings")).github_status_enabled, true);
  await page.keyboard.press("Escape");
  await field.getByText("#1", { exact: true }).waitFor();
  first.release();
  for (const pull of pulls) await field.getByText(pull.tag, { exact: true }).waitFor();
  await assertNoOverflow(page);
  await field.locator(":scope > *").last().scrollIntoViewIfNeeded();
  await capture("github-detail");
  await hoverTag(page, field, "#1 열림", "결제 화면 다듬기 · acme/shop");
  await hoverTag(page, field, "#5 접근 불가", "권한이 없거나 없는 저장소입니다");
  await hoverTag(page, field, "#6 확인 안 됨", "터미널에서 gh auth login이 필요합니다");
  await trigger.click();
  await verifyPullPicker(page, popover, capture);
  await page.keyboard.press("Escape");
  await popover.waitFor({ state: "hidden" });
  await field.getByText("#1 확인 안 됨", { exact: true }).waitFor();
  await trigger.click();
  await toggle.click();
  await field.getByText("#1 열림", { exact: true }).waitFor();
  // Off and on while a remote read waits: its late "off" answer must not stay.
  const late = holdRemote(true);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await late.arrived;
  await toggle.click();
  await field.getByText("#1 확인 안 됨", { exact: true }).waitFor();
  await toggle.click();
  await field.getByText("#1", { exact: true }).waitFor();
  late.release();
  for (const pull of pulls) await field.getByText(pull.tag, { exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await closeCanonAside(page);
  await mark(page, id, "open").waitFor();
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
    if (!before) await verifyPulls(page, server, projectId, repository, capture);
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
