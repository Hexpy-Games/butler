import { useEffect } from "react";
import { isProposalActionable } from "@/app/planProposal.ts";
import { useButlerStore } from "@/app/store.ts";
import { useComposerStore } from "./composerStore";

/** The proposal being revised, dropped once it can no longer be answered (a send, another chat). */
export function useProposalRevision() {
  const revising = useComposerStore((state) => state.revisingProposal);
  const actionable = useButlerStore((state) => Boolean(revising && isProposalActionable(state, revising.messageId)));
  useEffect(() => {
    if (revising && !actionable) useComposerStore.getState().setRevisingProposal(null);
  }, [revising, actionable]);
  return actionable ? revising : null;
}
