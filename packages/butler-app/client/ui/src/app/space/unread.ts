import { useDocumentAttended } from "../documentAttention.ts";
import { useButlerStore } from "../store.ts";
import type { SessionSummary } from "../types";
import { spaceActivity } from "./activity";
import type { SpaceRowData } from "./projection";

export const sessionWaits = (session?: SessionSummary): "attention" | "unread" | undefined =>
  session?.attention_required ? "attention" : session?.unread ? "unread" : undefined;

/**
 * True when the session has a finished reply the user has not seen. A chat
 * that is open in this attended window counts as seen: it is being read.
 */
export function useSessionUnread(session?: SessionSummary): boolean {
  const attended = useDocumentAttended();
  const onScreen = useButlerStore(
    (state) => state.view.kind === "session" && state.activeChatId === session?.id,
  );
  return Boolean(session?.unread) && !(attended && onScreen);
}

/** A reply is due to be marked read: it is unread and its turn has ended. */
export function readDue(session?: SessionSummary | null): boolean {
  return Boolean(session?.unread) && spaceActivity(session ?? undefined) !== "working";
}

const ancestorIndexes = new WeakMap<Map<string, SpaceRowData>, ReadonlySet<string>>();

/** Keys of unread sessions' ancestors and owning projects, including works' home conversations. */
export function unreadAncestors(rows: Map<string, SpaceRowData>): ReadonlySet<string> {
  const cached = ancestorIndexes.get(rows);
  if (cached) return cached;
  const keys = new Set<string>();
  for (const row of rows.values()) {
    if (!row.session?.unread) continue;
    for (const key of row.ancestors) keys.add(key);
    if (row.node.scopeProjectId) keys.add(`p:${row.node.scopeProjectId}`);
  }
  ancestorIndexes.set(rows, keys);
  return keys;
}

export function lastWaiting(rows: Map<string, SpaceRowData>, children: SpaceRowData[]): number {
  const ancestors = unreadAncestors(rows);
  for (let index = children.length - 1; index >= 0; index--) {
    const child = children[index]!;
    if (sessionWaits(child.session) || ancestors.has(child.node.key)) return index;
  }
  return -1;
}
