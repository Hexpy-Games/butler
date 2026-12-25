import type { ConversationMessage, QueuedMessageRecord, SessionView } from "../../../butler-protocol/src/index.ts";

/** A failed or stopped reply reads as ordinary text, not as a proposal. */
export function visibleProposal(message: ConversationMessage) {
  if (message.status === "failed" || message.status === "cancelled") return undefined;
  return message.incomplete ? undefined : message.plan_proposal;
}

/** The one proposal the person can still accept or ask to change; the server checks again. */
export function actionableProposal(view: SessionView, queue: readonly QueuedMessageRecord[]): ConversationMessage | undefined {
  if (view.active_turn || queue.some(queued => queued.state === "queued" || queued.state === "dispatching")) return undefined;
  const message = view.messages.findLast(message => message.role === "user" || message.plan_proposal);
  if (message?.role !== "assistant" || visibleProposal(message)?.status !== "pending") return undefined;
  return ["pending", "streaming", "retrying"].includes(message.status ?? "") ? undefined : message;
}
