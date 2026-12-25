import { useState } from "react";
import type { PlanProposalAcceptResult, SessionView } from "../../../butler-protocol/src/index.ts";
import { GatewayError } from "../../../butler-protocol/src/client/index.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { showToast } from "@/ds";
import { useAppLocale } from "@/i18n";
import { useConversation } from "./live";
import { actionableProposal } from "./planProposal";
import type { ChatControls } from "./useControls";
import type { useSessionQueue } from "./useSessionQueue";

export function usePlanProposals({ view, queue, controls, computerRemoved, reload, onRevise }: {
  view: SessionView | null; queue: ReturnType<typeof useSessionQueue>; controls: ChatControls;
  computerRemoved?: boolean; reload(): void; onRevise(): void;
}) {
  const { client } = useConversation();
  const appCopy = getAppCopy(useAppLocale());
  const [revisingId, setRevisingId] = useState<string | null>(null);
  const open = view && !computerRemoved ? actionableProposal(view, queue.view?.queued_messages ?? []) : undefined;
  const accept = async (messageId: string): Promise<boolean> => {
    if (!client || !view) return false;
    try {
      const result = await client.request<PlanProposalAcceptResult>(
        `/sessions/${encodeURIComponent(view.session_id)}/plan-proposals/${encodeURIComponent(messageId)}/accept`, { body: {} });
      controls.accepted(result.controls);
      return true;
    } catch (error) {
      showToast({ message: (error instanceof GatewayError && appCopy.serverErrors[error.code]) || appCopy.interfaceFeedback.planAcceptFailed, tone: "error" });
      return false;
    } finally { reload(); void queue.refresh(); }
  };
  const revise = (messageId: string) => {
    if (!controls.planMode) void controls.setPlanMode(true);
    setRevisingId(messageId);
    onRevise();
  };
  return { actionableId: open?.id, accept, revise,
    revisingTitle: open && open.id === revisingId ? open.plan_proposal?.title : undefined,
    cancelRevision: () => setRevisingId(null) };
}
