import { appCopy, useAppLocale } from "@/app/copy";
import { Typo } from "@/butler-ds";
import { GeneratedImages } from "../images/GeneratedImages";
import type { MessageRecord } from "@/app/types";
import type { RefreshFileUrls } from "@/hooks/useMessageFileSource";
import { MessageMarkdown } from "./MessageMarkdown";
import { useQuoteSource } from "./quotes";
import { AnswerBlocks } from "./AnswerBlocks";
import type { ReplyProposal } from "@/app/canonProposals";
import { visibleProposal } from "@/app/planProposal";
import { ProposalCard } from "./ProposalCard";

/** Text and structured answers keep the same order in every assistant body. */
export function AssistantReply({ message, proposals, refreshFileUrls }: { message: MessageRecord; proposals: readonly ReplyProposal[]; refreshFileUrls: RefreshFileUrls }) {
  const proposal = visibleProposal(message);
  const quoteSource = useQuoteSource(message);
  const text = <AssistantReplyText message={message} refreshFileUrls={refreshFileUrls} />;
  return <>
    {proposal ? <ProposalCard message={message} proposal={proposal}>{text}</ProposalCard> : text}
    <GeneratedImages message={message} />
    <AnswerBlocks quoteSource={quoteSource} sets={message.answer_blocks} proposals={proposals} messageId={message.id} replyText={message.text} sessionId={message.chat_id} turnId={message.turn_id} />
  </>;
}

export function AssistantReplyText({ message, refreshFileUrls }: { message: MessageRecord; refreshFileUrls: RefreshFileUrls }) {
  useAppLocale();
  const quoteSource = useQuoteSource(message);
  if (message.initiated?.kind === "work_failed") return <Typo.Body wrap="anywhere" data-test-class="initiated-work-failed">
    {appCopy.conversation.initiated.workFailed(message.initiated.state, message.initiated.reason_code)}
  </Typo.Body>;
  return <MessageMarkdown quoteSource={quoteSource} artifacts={message.artifacts} attachments={message.attachments}
    refreshFileUrls={refreshFileUrls} streaming={message.status === "streaming"} text={message.text} />;
}
