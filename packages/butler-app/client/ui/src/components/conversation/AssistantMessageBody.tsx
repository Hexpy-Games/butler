import { CanonProposalCards } from "../canon/CanonProposalCard.tsx";
import { useCanonProposals } from "../canon/useCanonProposal.ts";
import type { ReplyProposal } from "@/app/canonProposals";
import { useButlerStore } from "@/app/store.ts";
import { InitiatedApprovalLine } from "./InitiatedApprovalLine";
import { InitiatedPanels } from "./InitiatedPanels";
import { isGeneralChat } from "@/app/isGeneralChat";
import { projectTurnActivity } from "@/app/conversation-progress";
import { appCopy, useAppLocale } from "@/app/copy";
import type { MessageRecord } from "@/app/types";
import type { ReactNode } from "react";
import type { RefreshFileUrls } from "@/hooks/useMessageFileSource";
import { MessageBubble, MessageBubbleAttachments, Stack, Tag, Typo } from "@/butler-ds";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import { AssistantFailureNotice } from "./FailureNoticeContainer";
import { MessageLiveGroup, MessageTurnActivity, useKeptLiveActivity } from "./MessageTurnActivity";
import type { LiveTurnActivity } from "./TurnActivityPanel";
import { CompletedWorkBlocks } from "./CompletedWorkBlocks";
import { AnswerBlocks } from "./AnswerBlocks";
import { AssistantReply, AssistantReplyText } from "./AssistantReply";
import { PlanDocumentMessage } from "./PlanDocumentMessage";
import { ProposalCard } from "./ProposalCard";
import { visibleProposal } from "@/app/planProposal";
import { StewardParentProgress } from "./StewardParentProgress";
import type { AnchoredStewardProgress } from "./stewardParentProgressProjection";

export function AssistantMessageBody({ message, running, liveActivity, turnLiveBelow, failureNotice, stewardProgress, refreshFileUrls, attachedParts }: {
  message: MessageRecord;
  running: boolean;
  /** Live progress of the running turn; it fills the slot the completed summary takes. */
  liveActivity?: LiveTurnActivity;
  /** The turn's separate live row after this message shows its activity; the settled summary waits for it to end. */
  turnLiveBelow?: boolean;
  failureNotice: boolean;
  stewardProgress?: AnchoredStewardProgress;
  refreshFileUrls: RefreshFileUrls;
  /** Parts rendered after the answer (artifacts, changed files), before the live status line. */
  attachedParts?: ReactNode;
}) {
  useAppLocale();
  const { proposals, refresh } = useCanonProposals(message.canon_proposals ?? [], running);
  const kept = useKeptLiveActivity(liveActivity);
  const hasPhaseActivity = projectTurnActivity(message.turn_activity_rows ?? [], message.turn_id).phaseActivities.length > 0;
  const bubble = isGeneralChat(message.chat_id);
  const proposal = visibleProposal(message);
  const attachments = <AssistantAttachments message={message} proposals={proposals} refresh={refresh}>{attachedParts}</AssistantAttachments>;
  return (
    <>
      {!bubble && !turnLiveBelow && <MessageTurnActivity message={message} live={liveActivity} kept={kept} />}
      {!bubble && !running && !hasPhaseActivity && <CompletedWorkBlocks
        blocks={message.work_blocks}
        turnId={message.turn_id}
      />}
      {message.initiated?.kind === "canon_step" && <Typo.Caption tone="secondary" data-test-class="canon-step-activity">
        {message.initiated.plan_title ? appCopy.canon.queue.step(message.initiated.plan_title, message.initiated.epic_title ?? "")
          : appCopy.canon.queue.stepEpic(message.initiated.epic_title ?? "")}
      </Typo.Caption>}
      {message.initiated?.kind === "command_event" && <CommandReplyCaption command={message.initiated.command ?? ""} count={message.initiated.command_count ?? 1} />}
      <MessageLiveGroup live={liveActivity} kept={kept} bubble={bubble}>
        {bubble ? <>
          {message.initiated?.kind === "approval_needed" ? (
            <MessageBubble><InitiatedApprovalLine origin={message.initiated} /></MessageBubble>
          ) : failureNotice ? <AssistantFailureNotice message={message} />
            : proposal ? <ProposalCard message={message} proposal={proposal}>
              <AssistantReplyText message={message} refreshFileUrls={refreshFileUrls} />
            </ProposalCard>
            : message.text.trim() || message.initiated?.kind === "work_failed" ? (
            <MessageBubble><AssistantReplyText message={message} refreshFileUrls={refreshFileUrls} /></MessageBubble>
          ) : null}
          <MessageBubbleAttachments>
            {stewardProgress && <ErrorBoundary fallback={null}><StewardParentProgress progress={stewardProgress} /></ErrorBoundary>}
            {!failureNotice && <AnswerBlocks sets={message.answer_blocks} proposals={proposals} messageId={message.id} replyText={message.text}
              sessionId={message.chat_id} turnId={message.turn_id} />}
            {attachments}
          </MessageBubbleAttachments>
        </> : <>
          <AnswerReply message={message} proposals={proposals} failureNotice={failureNotice} stewardProgress={stewardProgress} refreshFileUrls={refreshFileUrls} />
          {attachments}
        </>}
      </MessageLiveGroup>
    </>
  );
}

/** Only the command truncates: how many others woke the reply stays visible. */
function CommandReplyCaption({ command, count }: { command: string; count: number }) {
  return (
    <Stack align="row" gap="xs" data-test-class="command-event-activity">
      <Typo.Caption tone="secondary" truncate shrink minWidth="0" literal>{appCopy.sessionInfo.commandReply(command)}</Typo.Caption>
      {count > 1 && <Typo.Caption tone="secondary" wrap="nowrap" shrink={false}>{appCopy.interfaceTemplates.more("", count - 1).trim()}</Typo.Caption>}
    </Stack>
  );
}

function AnswerReply({ message, proposals, failureNotice, stewardProgress, refreshFileUrls }: {
  message: MessageRecord;
  proposals: readonly ReplyProposal[];
  failureNotice: boolean;
  stewardProgress?: AnchoredStewardProgress;
  refreshFileUrls: RefreshFileUrls;
}) {
  const reply = failureNotice
    ? <AssistantFailureNotice message={message} />
    : <AssistantReply message={message} proposals={proposals} refreshFileUrls={refreshFileUrls} />;
  if (!stewardProgress) return reply;
  return (
    <Stack data-test-class="steward-message-content" gap="md">
      {reply}
      <ErrorBoundary fallback={null}>
        <StewardParentProgress progress={stewardProgress} />
      </ErrorBoundary>
    </Stack>
  );
}

function AssistantAttachments({ message, proposals, refresh, children }: {
  message: MessageRecord;
  proposals: readonly ReplyProposal[];
  refresh: (id: string) => Promise<void>;
  children: ReactNode;
}) {
  const sessionId = useButlerStore(state => state.activeChatId);
  const projectId = useButlerStore(state => state.sessionViews[sessionId]?.project_id
    ?? (state.sessionView?.session_id === sessionId ? state.sessionView.project_id : null) ?? null);
  return <>
    <CanonProposalCards proposals={proposals} refresh={refresh} sessionId={sessionId} projectId={projectId} answer={message.answer_blocks} />
    {message.question_summary?.map(question => (
      <Stack key={question.id} gap="none" data-test-class="assistant-question-summary">
        <Typo.Caption tone="tertiary">{question.eyebrow}</Typo.Caption>
        <Typo.Body wrap="anywhere">{question.title}</Typo.Body>
      </Stack>
    ))}
    {message.plan_document ? (
      <PlanDocumentMessage plan={message.plan_document} bubble={isGeneralChat(message.chat_id)} />
    ) : null}
    {(message.status === "cancelled" || message.incomplete === true) && (
      <div role="status">
        <Tag ariaLabel={message.incomplete === true ? appCopy.conversation.incompleteStatus : appCopy.conversation.stoppedStatus}>
          {message.incomplete === true ? appCopy.conversation.incompleteStatus : appCopy.conversation.stoppedStatus}
        </Tag>
      </div>
    )}
    {message.failure_notice && <AssistantFailureNotice message={message.failure_notice} />}
    {children}
    {message.limitation_codes?.includes("message_file_unavailable") && (
      <Tag ariaLabel={appCopy.conversation.attachmentUnavailable}>
        {appCopy.conversation.attachmentUnavailable}
      </Tag>
    )}
    <InitiatedPanels origin={message.initiated} />
  </>;
}
