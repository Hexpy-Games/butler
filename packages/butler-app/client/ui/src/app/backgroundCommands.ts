import { api } from "./api.ts";
import type { TimelineEvent } from "./types.ts";

/** One `run_command background` job of a session (`GET /sessions/{id}/background-commands`). */
export interface BackgroundCommand {
  id: string; command: string; cwd: string; port: number | null;
  running: boolean; exit_code: number | null; created_at: string;
  wake?: "exit" | "output" | null;
  title?: string | null;
}
type Reader = { commands: readonly BackgroundCommand[]; listeners: Set<() => void>; controller?: AbortController };
const EMPTY: readonly BackgroundCommand[] = [];
const readers = new Map<string, Reader>();
const path = (sessionId: string) => `/sessions/${encodeURIComponent(sessionId)}/background-commands`;

export const backgroundCommandsSnapshot = (sessionId: string) => readers.get(sessionId)?.commands ?? EMPTY;
export const stopBackgroundCommand = (sessionId: string, jobId: string) =>
  api(`${path(sessionId)}/${encodeURIComponent(jobId)}/stop`, { method: "POST", body: "{}" });
export const viewBackgroundCommand = (sessionId: string, jobId: string) =>
  api<{ id: string; url: string }>(`${path(sessionId)}/${encodeURIComponent(jobId)}/view`, { method: "POST", body: "{}" });

/** One demand-driven reader per session, refreshed by the App's existing event stream. */
export function observeBackgroundCommands(sessionId: string, listener: () => void): () => void {
  let reader = readers.get(sessionId);
  if (!reader) {
    reader = { commands: EMPTY, listeners: new Set() };
    readers.set(sessionId, reader);
    refreshBackgroundCommands(sessionId);
  }
  reader.listeners.add(listener);
  return () => {
    reader.listeners.delete(listener);
    if (!reader.listeners.size) { reader.controller?.abort(); readers.delete(sessionId); }
  };
}

export function refreshBackgroundCommands(sessionId: string) {
  const reader = readers.get(sessionId);
  if (!reader) return;
  reader.controller?.abort();
  const controller = new AbortController();
  reader.controller = controller;
  void api<{ commands: BackgroundCommand[] }>(path(sessionId), { signal: controller.signal }).then(page => {
    if (controller.signal.aborted || readers.get(sessionId) !== reader) return;
    reader.commands = page.commands;
    for (const listener of reader.listeners) listener();
  }).catch(() => { /* An unavailable list never fabricates a row. */ }).finally(() => {
    if (reader.controller === controller) reader.controller = undefined;
  });
}

export function publishBackgroundCommandsEvent(event: TimelineEvent) {
  if (event.type === "stream.reconcile_required") {
    for (const sessionId of readers.keys()) refreshBackgroundCommands(sessionId);
    return;
  }
  const session = (event.payload as { session?: { id?: unknown } } | undefined)?.session;
  if (event.type === "session.updated" && typeof session?.id === "string") refreshBackgroundCommands(session.id);
}
