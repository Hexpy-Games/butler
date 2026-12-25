import { api } from "./api.ts";
import type { CanonProposal, CanonProposalAnchor } from "../../../../../butler-protocol/src/canon-proposal-contracts.ts";
import type { TimelineEvent } from "./types.ts";
export type { CanonProposal, CanonProposalAnchor } from "../../../../../butler-protocol/src/canon-proposal-contracts.ts";
const listeners = new Map<string, Set<() => void>>();
const path = (id: string) => `/canon/proposals/${encodeURIComponent(id)}`;
export const getCanonProposal = (id: string, signal?: AbortSignal) => api<CanonProposal>(path(id), { signal });
export const resolveCanonProposal = (id: string, outcome: "accepted" | "declined", target?: { project_id?: string; new_name?: string }) =>
  api<{ ok: boolean; error?: { code: string } }>(path(id), { method: "POST", body: JSON.stringify({ outcome, ...target }) });
export function observeCanonProposal(id: string, listener: () => void) {
  let set = listeners.get(id);
  if (!set) { set = new Set(); listeners.set(id, set); }
  set.add(listener);
  return () => { set.delete(listener); if (!set.size) listeners.delete(id); };
}
export function publishCanonProposalEvent(event: TimelineEvent) {
  if (event.type === "stream.reconcile_required") for (const set of listeners.values()) for (const listener of set) listener();
  const id = (event.payload as Record<string, unknown> | undefined)?.proposal_id;
  if (event.type === "pending_asks.changed" && typeof id === "string") {
    for (const listener of listeners.get(id) ?? []) listener();
  }
}
const receiptOps = new Set(["epic.create", "epic.edit", "epic.move"]);
/** An applied proposal still being read: the chat already says which 과제 it changed. */
export type ReadingProposal = { proposal_id: string; state: "reading"; ids: string[] };
export type ReplyProposal = CanonProposal | ReadingProposal;
/** The 과제 a receipt box draws. The answer leaves out exactly these, so each 과제 has one card. */
export const receiptEpicIds = (proposals: readonly ReplyProposal[]) => [...new Set(proposals.flatMap(p =>
  p.state === "reading" ? p.ids
    : p.state === "applied" ? p.changes.flatMap(change => receiptOps.has(change.op) && change.id ? [change.id] : []) : []))];
/** What a reply draws. A loaded proposal alone decides; until then the chat's ids hold its place. `null` is a failed read: the answer keeps its cards. */
export function replyProposals(anchors: readonly Pick<CanonProposalAnchor, "proposal_id" | "epic_ids">[], loaded: ReadonlyMap<string, CanonProposal | null>): ReplyProposal[] {
  const owned = new Set(receiptEpicIds(anchors.flatMap(anchor => loaded.get(anchor.proposal_id) ?? [])));
  return anchors.flatMap(({ proposal_id, epic_ids }): ReplyProposal[] => {
    const proposal = loaded.get(proposal_id);
    if (proposal !== undefined) return proposal ? [proposal] : [];
    const ids = epic_ids?.filter(id => !owned.has(id)) ?? [];
    return ids.length ? [{ proposal_id, state: "reading", ids }] : [];
  });
}
