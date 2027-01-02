// The app's lists stand beside the icon rail: conversations, projects, and what
// one project holds. The general conversation is a place of its own on the rail.
import type { Locator, Page } from "playwright";

const cls = (name: string) => `[data-test-class~="${name}"]`;
/** The list on screen; one on its way out is inert. */
const LIST = `${cls("app-sidebar")}:not([inert] *)`;

export const list = (page: Page): Locator => page.locator(LIST);
/** A conversation's row, in whichever list holds it. */
export const chatRow = (page: Page, sessionId: string): Locator =>
  page.locator(`${LIST} [data-tree-item="s:${sessionId}"] ${cls("tree-row")}`).first();
export const projectRow = (page: Page, title: string): Locator =>
  page.locator(`${LIST} ${cls("project-row")}[aria-label="${title}"]`);

/** On a phone the rail and its list are one drawer. */
export async function showRail(page: Page): Promise<void> {
  const shell = page.locator(cls("mac-window"));
  await shell.waitFor();
  if (await shell.getAttribute("data-panel-layout") === "docked" || await shell.getAttribute("data-left-open") === "true") return;
  await page.locator(`${cls("chrome-floating-toggle-layer")} button`).click();
  await page.locator(`${cls("mac-window")}[data-left-open="true"]`).waitFor();
}

async function showSection(page: Page, section: "chats" | "projects"): Promise<void> {
  await showRail(page);
  const place = page.locator(cls(`rail-${section}`));
  const shell = page.locator(cls("mac-window"));
  const beside = await shell.getAttribute("data-left-open") === "true" || await shell.getAttribute("data-left-peek") === "true";
  const listed = await place.getAttribute("aria-current") === "page" && beside;
  if (!listed) await place.click();
  await page.locator(`${cls(`rail-${section}`)}[aria-current="page"]`).waitFor();
  await list(page).waitFor();
}

export async function openGeneralChat(page: Page): Promise<void> {
  await showRail(page);
  await page.locator(cls("rail-butler")).click();
}

export async function openSchedules(page: Page): Promise<void> {
  await showRail(page);
  await page.locator(cls("rail-schedules")).click();
}

/** Pressing 대화 from another place goes back to the conversation last open there. */
export async function returnToChats(page: Page): Promise<void> {
  await showRail(page);
  await page.locator(cls("rail-chats")).click();
}

/** The conversations outside projects. */
export const showChats = (page: Page): Promise<void> => showSection(page, "chats");

export async function openChat(page: Page, sessionId: string): Promise<void> {
  await showChats(page);
  await chatRow(page, sessionId).click();
}

export async function showProjects(page: Page): Promise<void> {
  await showSection(page, "projects");
  const back = page.locator(`${LIST} ${cls("project-list-back")}`);
  await back.or(page.locator(`${LIST} ${cls("project-row")}`)).or(page.locator(`${LIST} ${cls("list-empty")}`)).first().waitFor();
  if (await back.isVisible()) await back.click();
}

/** A project's plans and conversations. */
export async function showProject(page: Page, title: string): Promise<void> {
  await showRail(page);
  if (await page.locator(`${LIST}[aria-label="${title}"]`).isVisible()) return;
  await showProjects(page);
  await projectRow(page, title).click();
  await page.locator(`${LIST} ${cls("project-dashboard-row")}`).waitFor();
}

export async function openProjectDashboard(page: Page, title: string): Promise<void> {
  await showProject(page, title);
  await page.locator(`${LIST} ${cls("project-dashboard-row")}`).click();
}

export async function openProjectChat(page: Page, project: string, sessionId: string): Promise<void> {
  await showProject(page, project);
  await chatRow(page, sessionId).click();
}

export async function openNewChat(page: Page): Promise<void> {
  await showChats(page);
  await page.locator(`${LIST} ${cls("list-new-chat")}`).click();
}

/** Conversations by group, or by day. */
export async function sortChats(page: Page, by: "group" | "recent"): Promise<void> {
  await showChats(page);
  await page.locator(`${LIST} ${cls("list-more")}`).click();
  await page.getByRole("menuitemradio").nth(by === "group" ? 1 : 0).click();
  await page.getByRole("menu").waitFor({ state: "hidden" });
}

/** Narrows the list on screen to a choice in its filter menu. */
export async function filterList(page: Page, choice: string): Promise<void> {
  await page.locator(`${LIST} ${cls("list-filter")}`).click();
  await page.getByRole("menuitemradio", { name: choice, exact: true }).click();
  await page.getByRole("menu").waitFor({ state: "detached" });
  await page.mouse.move(0, 0); // A row under the pointer shows its menu in place of its state.
}

/** On a phone a notification lies over the first rows of the drawer: put it away when it comes up, as a person would. */
export async function closeToasts(page: Page): Promise<void> {
  const toast = page.locator('[data-sonner-toast][data-removed="false"]').first();
  await page.addLocatorHandler(toast, () => toast.locator("[data-close-button]").click(), { noWaitAfter: true });
}
