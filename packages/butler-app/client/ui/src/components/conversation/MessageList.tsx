import { useConversationRequest } from "./ConversationRequestContext.tsx";
import { memo, useMemo, type MouseEvent } from "react";
import { useAnswerDrafts, draftTurns, withDraftMessages } from "@/app/answerDrafts";
import { ConversationSelectionBar } from "./ConversationSelectionBar";
import { TranscriptRows } from "./TranscriptRows";
import { SessionBranchSeed } from "./SessionBranchSeed";
import { ImportedConversationCard } from "./ImportedConversationCard";
import type { MessageRecord, TurnProgressSnapshot } from "@/app/types.ts";
import { useButlerStore } from "@/app/store.ts";
import { useMessageNavigation } from "@/app/messageNavigation";
import { ScrollToBottomButton } from "./ScrollToBottomButton";
import { useMessageList } from "./hooks/useMessageList";
import { useMessageListLayout } from "./hooks/useMessageListLayout";
import { Box, type ConversationColumnRect, ConversationScroll, MessageListSurface, MessageRow } from "@/butler-ds";
import { openConversationLink } from "@/components/browser/browserBridge";
import { useEnteringMessageIds } from "./hooks/useEnteringMessageIds";
import { useQueuedConversation } from "./hooks/useQueuedConversation";

interface MessageListProps {
  onColumnRect?: (rect: ConversationColumnRect) => void;
  messages: MessageRecord[];
  turnProgress: Record<string, TurnProgressSnapshot>;
  bottomReserve: number;
  isSending: boolean;
}

function MessageListComponent({ messages, turnProgress, bottomReserve, isSending, onColumnRect }: MessageListProps) {
  const activeChatId = useButlerStore((state) => state.activeChatId);
  const summary = useButlerStore((state) => state.summary);
  const page = useMessageNavigation(state => state.page?.sessionId === activeChatId ? state.page : null);
  const turns = useAnswerDrafts(state => draftTurns(state, activeChatId));
  const displayMessages = useMemo(() => page ? page.messages : withDraftMessages(messages, turns, activeChatId), [page, messages, turns, activeChatId]);
  const sending = !page && isSending;
  const list = useMessageList(displayMessages, summary, turnProgress, sending, !page);
  const { visibleMessages, progressRows, turnState, turnStartedAt, turnId, showTurnActivity, itemCount: messageItemCount } = list;

  const liveActivity = useMemo(() => ({ rows: progressRows, state: turnState, startedAt: turnStartedAt, turnId }),
    [progressRows, turnState, turnStartedAt, turnId]);
  const enteringIds = useEnteringMessageIds(visibleMessages, page ? `page:${activeChatId}` : activeChatId);
  const queue = useQueuedConversation(visibleMessages, activeChatId);
  const request = useConversationRequest();
  // A request asked before Butler wrote anything belongs in its own row, not inside the user's bubble.
  const anchored = request?.active && visibleMessages.some(message => message.id === request.sourceMessageId && message.role !== "user");
  const requestIndex = messageItemCount + queue.items.length;
  const itemCount = requestIndex + (request?.active && !anchored ? 1 : 0);
  const layout = useMessageListLayout({
    visibleMessages, showTurnActivity, itemCount, bottomReserve, activeChatId, isSending: sending,
    queuedKeys: queue.keys, branchSeed: summary?.branch_seed, imported: summary?.imported,
  });

  const { parentRef, seedRef, topOffset, virtualListHeight, scrollState, detached, returnToBottom } = layout;

  function onTranscriptLinkClick(event: MouseEvent<HTMLElement>) {
    if (event.defaultPrevented) return;
    const link = (event.target as Element).closest<HTMLAnchorElement>("a[href]");
    if (!link || link.hasAttribute("download") || link.getAttribute("data-butler-link-target") === "external") return;
    const url = new URL(link.href);
    if (url.protocol !== "http:" && url.protocol !== "https:") return;
    event.preventDefault();
    void openConversationLink(url.href, activeChatId);
  }

  return (
    <>
      <ConversationScroll virtualized scrollRef={parentRef}>
        <Box data-butler-link-session={activeChatId} onClick={onTranscriptLinkClick}>
          <MessageListSurface height={virtualListHeight} onColumnRect={onColumnRect}>
            {/* The header fills the virtualizer's paddingStart and takes the same top offset as the transcript rows. */}
            {(summary?.branch_seed || summary?.imported) && <MessageRow role="assistant" rowRef={seedRef} offsetY={topOffset}>
              {summary.branch_seed && <SessionBranchSeed />}
              {summary.imported && <ImportedConversationCard key={activeChatId} imported={summary.imported} />}
            </MessageRow>}
            <TranscriptRows list={list} layout={layout} queue={queue} request={request} anchored={anchored}
              enteringIds={enteringIds} liveActivity={liveActivity} activeChatId={activeChatId}
              requestIndex={requestIndex} imported={summary?.imported} />
          </MessageListSurface>
        </Box>
      </ConversationScroll>
      <ConversationSelectionBar />
      {scrollState.isAwayFromBottom || detached ? (
        <ScrollToBottomButton
          hasUnreadMessages={!detached && scrollState.hasUnreadMessages}
          onScrollToBottom={returnToBottom}
        />
      ) : null}
    </>
  );
}
export const MessageList = memo(
  MessageListComponent,
  (previous, next) =>
    previous.messages === next.messages &&
    previous.turnProgress === next.turnProgress &&
    previous.bottomReserve === next.bottomReserve &&
    previous.isSending === next.isSending &&
    previous.onColumnRect === next.onColumnRect,
);
MessageList.displayName = "MessageList";
