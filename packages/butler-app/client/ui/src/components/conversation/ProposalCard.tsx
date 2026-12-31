import { appCopy, useAppLocale } from "@/app/copy.ts";
import { isProposalActionable } from "@/app/planProposal.ts";
import { useButlerStore } from "@/app/store.ts";
import type { MessageRecord, PlanProposalRecord } from "@/app/types";
import { Button, ButtonContainer, ListChecks, MessageCard } from "@/butler-ds";
import { useState, type ReactNode } from "react";
import { useComposerStore } from "./composerStore";
import { focusComposer } from "./editor/focusComposer";
import { substitutedModel } from "./hooks/composerSubmitControls";

export function ProposalCard({ message, proposal, children }: {
  message: MessageRecord;
  proposal: PlanProposalRecord;
  /** The reply text, which is the proposal itself. */
  children: ReactNode;
}) {
  useAppLocale();
  const actionable = useButlerStore((state) => isProposalActionable(state, message.id));
  return <MessageCard aria-label={proposal.title} data-test-class="plan-proposal-card" role="region"
    icon={<ListChecks size="lg" />} title={proposal.title}
    detail={proposal.status === "accepted" ? appCopy.composer.proposalAccepted : undefined}
    footer={actionable ? <ProposalActions message={message} title={proposal.title} /> : undefined}>
    {children}
  </MessageCard>;
}

function ProposalActions({ message, title }: { message: MessageRecord; title: string }) {
  const accept = useButlerStore((state) => state.acceptPlanProposal);
  const [pending, setPending] = useState(false);
  const requestChanges = () => {
    const composer = useComposerStore.getState();
    if (!composer.planMode) composer.handlePlanModeChange(true);
    composer.setRevisingProposal({ messageId: message.id, title });
    composer.setEngaged(true);
    window.requestAnimationFrame(() => focusComposer(composer.textAreaRef?.current));
  };
  const acceptProposal = async () => {
    setPending(true);
    await accept(message.chat_id!, message.id, substitutedModel());
    setPending(false);
  };
  return <ButtonContainer size="sm" justify="end">
    <Button disabled={pending} onClick={requestChanges} size="sm" type="button" variant="secondary">{appCopy.composer.proposalRevise}</Button>
    <Button disabled={pending} onClick={() => void acceptProposal()} size="sm" type="button">{appCopy.composer.planAccept}</Button>
  </ButtonContainer>;
}
