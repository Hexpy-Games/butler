import type { TimelineEvent } from "./types.ts";
const listeners = new Set<() => void>();
export function subscribeCanonGitEvents(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}
/** A finished turn may have changed the repository; a reconcile may have missed that. */
export function publishCanonGitEvent(event: TimelineEvent): void {
  if (event.type === "turn.state_changed") {
    const state = (event.payload as { turn?: { state?: string } } | undefined)?.turn?.state;
    if (state !== "delivered" && state !== "failed" && state !== "cancelled") return;
  } else if (event.type !== "stream.reconcile_required") return;
  for (const listener of listeners) listener();
}
