import { api } from "./api.ts";
import { ACTIVE_TURN_STATES } from "./constants.ts";
import { appCopy } from "./copy.ts";
import { notifyError } from "./notifications.ts";
import { publishSessionControls } from "./serverControls.ts";
import type { ButlerStore } from "./store.ts";
import type { ComposerControls, MessageRecord, PlanProposalAcceptView, PlanProposalRecord } from "./types.ts";

/** A failed or stopped reply reads as ordinary text, not as a proposal. */
export function visibleProposal(message: MessageRecord): PlanProposalRecord | undefined {
  if (message.status === "failed" || message.status === "cancelled") return undefined;
  return message.incomplete || message.failure_notice ? undefined : message.plan_proposal;
}

/** Whether the person can still accept this proposal or ask to change it; the server checks again. */
export function isProposalActionable(state: ButlerStore, messageId: string): boolean {
  const index = state.messages.findIndex((message) => message.id === messageId);
  const message = state.messages[index];
  if (!message || message.chat_id !== state.activeChatId) return false;
  if (visibleProposal(message)?.status !== "pending") return false;
  if (["pending", "streaming", "retrying"].includes(message.status ?? "")) return false;
  if (state.summary?.turn_state && ACTIVE_TURN_STATES.has(state.summary.turn_state)) return false;
  if (state.sessionQueue.some((queued) => queued.state === "queued" || queued.state === "dispatching")) return false;
  return !state.messages.slice(index + 1).some((later) => later.role === "user" || later.plan_proposal);
}

export async function requestPlanProposalAccept(
  sessionId: string,
  messageId: string,
  controls: Pick<ComposerControls, "model" | "reasoningEffort">,
  set: (update: (state: ButlerStore) => Partial<ButlerStore>) => void,
  get: () => ButlerStore,
): Promise<void> {
  try {
    const data = await api<PlanProposalAcceptView>(
      `/sessions/${encodeURIComponent(sessionId)}/plan-proposals/${encodeURIComponent(messageId)}/accept`,
      { method: "POST", body: JSON.stringify({ model: controls.model, reasoning_effort: controls.reasoningEffort }) },
    );
    publishSessionControls(data.controls);
    if (get().activeChatId !== sessionId) return;
    set((state) => ({
      messages: state.messages.map((message) =>
        message.id === data.message.id ? { ...message, ...data.message } : message),
      sessionQueue: data.queue.queued_messages,
    }));
    void get().refreshSessionView(sessionId);
  } catch (error) {
    notifyError(error, appCopy.interfaceFeedback.planAcceptFailed, { id: `plan-accept-${messageId}` });
    void get().refreshSessionView(sessionId);
  }
}
