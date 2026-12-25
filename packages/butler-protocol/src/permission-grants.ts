/** `GET /authority-permissions` rows and their settings grouping, shared by desktop and mobile. */
export type GrantScope = "conversation" | "project" | "always";
export type GrantKind = "command" | "fileRead" | "fileWrite" | "browser" | "network" | "tool" | "conversation" | "other";
export interface GrantRef { grant_ref: string; session_id: string }
export interface GrantRecord extends GrantRef {
  effect?: "allow" | "deny" | "ask";
  capability: string; target: string; cwd: string | null; scope: GrantScope;
  session_title: string | null; project_id: string | null; project_name: string | null;
  workspace_path: string; created_at: string;
}
export interface AuthorityPermissionsView { permissions: GrantRecord[] }
export interface GrantedRow {
  key: string; kind: GrantKind; target: string; cwd: string | null; scope: GrantScope;
  effect: "allow" | "deny" | "ask";
  places: Map<string, string | null>; project: string | null; createdAt: string; refs: GrantRef[];
}

export function grantKind(capability: string): GrantKind {
  if (capability === "run_command" || capability === "run_command_remote_observation") return "command";
  if (capability === "read_file" || capability === "list_files" || capability === "grep_files") return "fileRead";
  if (capability === "write_file" || capability === "edit_file") return "fileWrite";
  if (capability.startsWith("browser_")) return "browser";
  if (/^(web_|fetch_|http_)/u.test(capability)) return "network";
  if (capability === "call_mcp_tool") return "tool";
  if (capability === "manage_conversation_sessions") return "conversation";
  return "other";
}

/** Browser site scopes (Rust `site_scope` / `signed_in_scope`). */
const BROWSER_SITE = /^browser:(signed_out|signed_in):(\S+)$/u;

/** A grant target as shown: a signed-out site scope reads as its site, a signed-in one as its site plus `labels.signedIn`, the chat deletion scope as `labels.deleteConversation`; any other target as stored. */
export function grantTargetText(target: string, labels: { signedIn: string; deleteConversation: string }): string {
  if (target === "conversation:delete") return labels.deleteConversation;
  const scope = BROWSER_SITE.exec(target);
  return !scope ? target : scope[1] === "signed_in" ? `${scope[2]} · ${labels.signedIn}` : scope[2]!;
}

/** Group by the approved public identity, retaining every storage reference and conversation. */
export function groupGrants(records: readonly GrantRecord[]): GrantedRow[] {
  const rows = new Map<string, GrantedRow>();
  for (const record of records) {
    const kind = grantKind(record.capability);
    const effect = record.effect ?? "allow";
    const key = JSON.stringify([kind, effect, record.target, record.cwd, record.scope, record.project_id]);
    const row: GrantedRow = rows.get(key) ?? {
      key, kind, effect, target: record.target, cwd: record.cwd, scope: record.scope,
      places: new Map(), project: record.project_name, createdAt: record.created_at, refs: [],
    };
    row.places.set(record.session_id, record.session_title);
    if (record.created_at > row.createdAt) row.createdAt = record.created_at;
    row.refs.push({ grant_ref: record.grant_ref, session_id: record.session_id });
    rows.set(key, row);
  }
  return [...rows.values()].sort((a, b) => b.createdAt.localeCompare(a.createdAt));
}
