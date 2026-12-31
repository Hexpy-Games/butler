import { useActiveCanonEpic } from "../canon/useActiveCanonEpic.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import { sessionFromNavigation } from "@/app/utils";
import type { RefObject } from "react";
import { Box, ComposerCardExpandedBody } from "@/butler-ds";
import { ComposerAttachments } from "./ComposerAttachments";
import { ComposerFileInput } from "./ComposerFileInput";
import { MessageQuotes } from "./MessageQuotes";
import { ComposerTextArea } from "./ComposerTextArea";
import type { useComposerComputers } from "./hooks/useComposerComputers";
import { ComposerToolbar } from "./ComposerToolbar";
import { ComposerAuthorityDecisionSurface } from "./ComposerAuthorityDecisionSurface";
import { PendingInstructionCard, usePendingInstructions } from "./PendingInstructionCard";
import { ComposerDecisionAttachment } from "./ComposerDecisionAttachment";
import type { ComposerAuthorityDecision } from "./useComposerAuthorityDecision";
import { useComposerStore } from "./composerStore";
import { useProposalRevision } from "./useProposalRevision";

export function ComposerInputSurface({
  location,
  fileInputRef,
  onFiles,
  authorityDecision,
}: {
  location: ReturnType<typeof useComposerComputers>;
  fileInputRef: RefObject<HTMLInputElement | null>;
  onFiles: (files: FileList | null) => void;
  authorityDecision?: ComposerAuthorityDecision;
}) {
  useAppLocale();
  const quotes = useComposerStore(state => state.quotes);
  const sessionId = useComposerStore(state => state.draftSessionId);
  const removeQuote = useComposerStore(state => state.removeQuote);
  const epic = useActiveCanonEpic();
  const revising = useProposalRevision();
  const { item, computerName, refresh, remove } = usePendingInstructions();
  const computerRemoved = useButlerStore(({ navigation, activeChatId }) => {
    const session = sessionFromNavigation(navigation, activeChatId);
    return Boolean(session?.computer_id && !session.computer_name);
  });
  if (authorityDecision && !authorityDecision.composingMessage) {
    return <ComposerAuthorityDecisionSurface decision={authorityDecision} />;
  }
  if (!authorityDecision && item) {
    return <PendingInstructionCard key={item.id} {...{ item, refresh, remove }}
      computerName={computerName ?? appCopy.computers.removedComputer} />;
  }
  const placeholder = computerRemoved ? appCopy.computers.removedComputerSend
    : authorityDecision ? undefined : revising ? appCopy.composer.proposalRevisePlaceholder : epic ? appCopy.canon.epicPlaceholder : undefined;
  return (
    <>
      <ComposerCardExpandedBody>
        {authorityDecision ? (
          <ComposerDecisionAttachment title={authorityDecision.title} label={appCopy.interfaceTemplates.pendingApprovals(authorityDecision.pendingCount)} onShowDecision={authorityDecision.onShowDecision} />
        ) : revising ? (
          <ComposerDecisionAttachment testClass="composer-proposal-revision" title={revising.title} label={appCopy.composer.proposalRevise}
            onShowDecision={() => useComposerStore.getState().setRevisingProposal(null)} />
        ) : null}
        {quotes.length > 0 && <Box paddingX="lg" paddingY="md"><MessageQuotes quotes={quotes} sessionId={sessionId} onRemove={removeQuote} /></Box>}
        <ComposerTextArea placeholder={placeholder} />
        <ComposerAttachments />
      </ComposerCardExpandedBody>
      <ComposerToolbar location={location} computerRemoved={computerRemoved} />
      <ComposerFileInput inputRef={fileInputRef} onFiles={onFiles} />
    </>
  );
}
