import { create } from "zustand";
import { spaceActivity } from "./space/activity.ts";
import { projectSpace, type SpaceRowData } from "./space/projection.ts";
import { useButlerStore } from "./store.ts";
import type { AppView, SessionSummary } from "./types.ts";
import { parseDraftChatId } from "./utils.ts";

export type ListSection = "chats" | "projects";
export type ListFilter = "all" | "running" | "attention" | "pinned";
/** What a project's contents show; `open` leaves out what is finished. */
export type InsideFilter = "open" | "done" | "all" | "attention" | "pinned";
type Route = { chatId: string } | { view: AppView };

interface Lists {
  section: ListSection;
  /** The project whose contents the list shows; null shows the project list. */
  projectId: string | null;
  filter: ListFilter;
  /** The filter inside the project; the list it was opened from keeps its own. */
  inside: InsideFilter;
  grouped: boolean;
  last: Partial<Record<ListSection, Route>>;
  show: (section: ListSection, projectId?: string | null) => void;
}
export const useLists = create<Lists>(set => ({
  section: "chats", projectId: null, filter: "all", inside: "open", grouped: false, last: {},
  show: (section, projectId = null) => set(state => ({
    section, projectId, filter: state.section === section ? state.filter : "all",
    inside: state.projectId === projectId ? state.inside : "open",
  })),
}));

type Place = { view: AppView; activeChatId: string };
/** The project the screen belongs to, if any. */
export function placeProject({ view, activeChatId }: Place, scope?: string | null): string | null {
  if (view.kind === "project-dashboard" || view.kind === "plan-overview") return view.projectId;
  return view.kind === "session" ? parseDraftChatId(activeChatId).projectId ?? scope ?? null : null;
}
/** Which list the screen is an item of; the general chat and full pages belong to none. */
export function placeSection(place: Place, scope?: string | null): ListSection | null {
  if (placeProject(place, scope)) return "projects";
  return place.view.kind === "session" && place.activeChatId !== "general" ? "chats" : null;
}
export const chatScope = (rows: Map<string, SpaceRowData>, chatId: string) =>
  rows.get(`s:${chatId}`)?.node.scopeProjectId ?? null;

/** Return to where the section was left; a section never visited opens its newest item. */
export function openSection(section: ListSection): void {
  const app = useButlerStore.getState(), rows = projectSpace(app.navigation);
  const last = useLists.getState().last[section];
  useLists.getState().show(section);
  if (last && "chatId" in last && (rows.has(`s:${last.chatId}`) || last.chatId.startsWith("draft:"))) { app.openSession(last.chatId); return; }
  // A project deleted since is not a place to return to.
  if (last && "view" in last && listProjects(rows).some(row => row.node.entityId === placeProject({ view: last.view, activeChatId: "" }))) {
    app.setView(last.view); return;
  }
  if (section === "chats") { app.openNewChat(); return; }
  const project = listProjects(rows)[0];
  if (project) app.openProjectDashboard(project.node.entityId);
}

const byTime = (a: SpaceRowData, b: SpaceRowData) => b.updatedAt.localeCompare(a.updatedAt) || a.node.key.localeCompare(b.node.key);
export const listProjects = (rows: Map<string, SpaceRowData>) => [...rows.values()].filter(row => row.project).sort(byTime);
export const listChats = (rows: Map<string, SpaceRowData>) => [...rows.values()]
  .filter(row => row.session && row.node.entityId !== "general" && !row.node.scopeProjectId && !row.session.project_id).sort(byTime);

export function matchesFilter(filter: ListFilter | InsideFilter, pinned: boolean, sessions: Array<SessionSummary | undefined>): boolean {
  if (filter === "all" || filter === "open") return true;
  if (filter === "done") return false;
  if (filter === "pinned") return pinned;
  return sessions.some(session => spaceActivity(session) === (filter === "running" ? "working" : "attention"));
}

export type DayKey = "today" | "yesterday" | "week" | "month" | "older";
/** The calendar run a time falls in, seen from `now`. */
export function dayKey(at: string, now = new Date()): DayKey {
  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const days = Math.ceil((midnight - Date.parse(at)) / 86_400_000);
  if (!(days > 0)) return "today";
  return days === 1 ? "yesterday" : days <= 7 ? "week" : days <= 30 ? "month" : "older";
}
