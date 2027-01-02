import { api } from "@/app/api";

export const SESSION_IMPORT_SOURCE = "claude-code";
export type SessionImportDays = 30 | 90 | 0;

export interface SourceConversation {
  id: string;
  title: string | null;
  cwd: string | null;
  first_at: string | null;
  last_at: string | null;
  imported: boolean;
}

export interface SessionImportList {
  conversations: SourceConversation[];
  folders: { path: string; project: "existing" | "new" | "none" }[];
}

export type SessionImportResult =
  | { kind: "import"; imported: number; already_there: number; unreadable: number; without_project: number;
      skipped_with_project: number; new_projects: number; hooks: number; permission_rules: number; stopped: boolean }
  | { kind: "undo"; removed: number; kept: number; new_projects: number };

export type SessionImportRun =
  | { state: "importing" | "undoing"; run_id: string; done: number; total: number }
  | { state: "idle"; run_id?: string; result?: SessionImportResult | null; undoable?: boolean };

const path = "/security/agent-import/sessions";
const action = <T>(op: string, body: unknown) =>
  api<T>(`${path}/${op}`, { method: "POST", body: JSON.stringify(body) });

export const listSessionImports = (days: SessionImportDays) =>
  api<SessionImportList>(`${path}?source=${SESSION_IMPORT_SOURCE}&days=${days}`);
export const readSessionImportRun = () => api<SessionImportRun>(`${path}/run?source=${SESSION_IMPORT_SOURCE}`);
export const startSessionImport = (ids: string[]) => action<{ run_id: string }>("start", { source: SESSION_IMPORT_SOURCE, ids });
export const stopSessionImport = () => action<Record<string, never>>("stop", {});
export const undoSessionImport = (run_id: string) => action<{ run_id: string }>("undo", { run_id });
