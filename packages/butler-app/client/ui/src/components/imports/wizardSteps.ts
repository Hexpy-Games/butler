import { allItems, countItems, type Choice } from "./agentItems";
import type { AgentImportSource } from "../settings/agentImportApi";
import { SESSION_IMPORT_SOURCE, type SessionImportList, type SourceConversation } from "../settings/sessionImportApi";

export type Step = "tools" | "items" | "chats" | "memory" | "review" | "run";
export type View = Step | "undo" | "undone";
export type WizardStep = { view: Step; itemsKey?: string };
export type FolderKind = SessionImportList["folders"][number]["project"];

interface Picks {
  sources: AgentImportSource[];
  toolPicks: Record<string, boolean>;
  choices: Record<string, Choice>;
  memoryPicked: boolean;
  memoryText: string;
  picks: ReadonlyMap<string, SourceConversation>;
  folders: ReadonlyMap<string, FolderKind>;
}

export const hasNew = (source: AgentImportSource) => countItems(source, allItems(source)) > 0 || Boolean(source.conversations);

export const toolPicked = (picks: Picks, source: AgentImportSource) =>
  hasNew(source) && (picks.toolPicks[source.key] ?? true);

export const choiceOf = (picks: Picks, source: AgentImportSource) => picks.choices[source.key] ?? allItems(source);

export const itemPages = (picks: Picks) => picks.sources.filter(source =>
  toolPicked(picks, source) && countItems(source, allItems(source)) > 0);

export function wizardSteps(picks: Picks, memoryEnabled: boolean): WizardStep[] {
  const steps: WizardStep[] = [{ view: "tools" }, ...itemPages(picks).map(source => ({ view: "items" as const, itemsKey: source.key }))];
  if (picks.sources.some(source => toolPicked(picks, source) && source.conversations)) steps.push({ view: "chats" });
  if (memoryEnabled && picks.memoryPicked) steps.push({ view: "memory" });
  return [...steps, { view: "review" }, { view: "run" }];
}

export function wizardSelection(picks: Picks, memoryEnabled: boolean) {
  const tools = picks.sources.filter(source => toolPicked(picks, source));
  const chatSource = tools.find(source => source.key === SESSION_IMPORT_SOURCE && source.conversations);
  const chats = chatSource ? [...picks.picks.values()] : [];
  const settings = itemPages(picks).flatMap(source => {
    const available = allItems(source);
    const picked = choiceOf(picks, source);
    const choice = {
      instructions: picked.instructions && available.instructions,
      servers: picked.servers.filter(name => available.servers.includes(name)),
    };
    return countItems(source, choice) > 0 ? [{ source, choice }] : [];
  });
  const memory = memoryEnabled && picks.memoryPicked ? picks.memoryText.trim() : "";
  const projects = [...new Set(chats.flatMap(chat => chat.cwd && picks.folders.get(chat.cwd) === "new" ? [chat.cwd] : []))];
  return { tools, chatSource, chats, settings, memory, projects, any: Boolean(chats.length || settings.length || memory) };
}
