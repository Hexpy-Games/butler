import { MessageRow } from "@/butler-ds";
import type { SessionSummaryView } from "@/app/types";
import { isGeneralChat } from "@/app/isGeneralChat";
import { MessageItem } from "./MessageItem";
import { TurnActivityMessage } from "./TurnActivityMessage";
import { QueuedMessageItem } from "./QueuedMessageItem";
import type { useMessageList } from "./hooks/useMessageList";
import type { useMessageListLayout } from "./hooks/useMessageListLayout";
import type { useQueuedConversation } from "./hooks/useQueuedConversation";
import { ConversationRequestSlot, type useConversationRequest } from "./ConversationRequestContext";
import type { LiveTurnActivity } from "./TurnActivityPanel";

interface TranscriptRowsProps {
  list: ReturnType<typeof useMessageList>;
  layout: ReturnType<typeof useMessageListLayout>;
  queue: ReturnType<typeof useQueuedConversation>;
  request: ReturnType<typeof useConversationRequest>;
  anchored: boolean | undefined;
  enteringIds: Set<string>;
  liveActivity: LiveTurnActivity;
  activeChatId: string;
  requestIndex: number;
  imported?: SessionSummaryView["imported"];
}

/** Presentation rows share the transcript's virtual layout, without entering message history. */
export function TranscriptRows({ list, layout, queue, request, anchored, enteringIds, liveActivity, activeChatId, requestIndex, imported }: TranscriptRowsProps) {
  const { visibleMessages, firstExternalUserMessageId, progressRows, turnState, turnStartedAt, turnId, liveMessageId, showTurnActivity, delegatedProgress,
    itemCount: messageItemCount, copiedMessageId, copyAssistantMessage, copyContextMenuText, assistantFooterMetaById, anchoredStewardProgress } = list;
  const { rowVirtualizer, topOffset } = layout;
  return rowVirtualizer.getVirtualItems().map((virtualRow) => {
    if (request?.active && !anchored && virtualRow.index === requestIndex) return <MessageRow key="pending-request" role="assistant"
      index={virtualRow.index} rowRef={rowVirtualizer.measureElement} offsetY={virtualRow.start + topOffset}>
      <ConversationRequestSlot setTarget={request.setTarget} />
    </MessageRow>;
    const queued = queue.items[virtualRow.index - messageItemCount];
    if (queued) return <QueuedMessageItem key={`queued-${queued.key}`} item={queued} queue={queue}
      virtualRow={virtualRow} topOffset={topOffset} rowVirtualizer={rowVirtualizer} />;
    if (showTurnActivity && virtualRow.index === visibleMessages.length) {
      return (
        <TurnActivityMessage
          key="active-turn-activity"
          virtualRow={virtualRow}
          topOffset={topOffset}
          progressRows={progressRows}
          turnState={turnState}
          startedAt={turnStartedAt}
          turnId={turnId}
          rowVirtualizer={rowVirtualizer}
          chat={isGeneralChat(activeChatId)}
          delegated={delegatedProgress}
        />
      );
    }
    const message = visibleMessages[virtualRow.index];
    if (!message) return null;
    return (
      <MessageItem
        key={virtualRow.key}
        message={message}
        virtualRow={virtualRow}
        topOffset={topOffset}
        copied={copiedMessageId === message.id}
        entering={enteringIds.has(message.id) && (queue.wasQueued(message.id) ? "delivered" : true)}
        footerMeta={assistantFooterMetaById.get(message.id) ?? null}
        onCopyAssistantMessage={copyAssistantMessage}
        onCopyContextMenuText={copyContextMenuText}
        rowVirtualizer={rowVirtualizer}
        stewardProgress={anchoredStewardProgress.get(message.id)}
        liveActivity={message.id === liveMessageId ? liveActivity : undefined}
        turnLiveBelow={showTurnActivity && !delegatedProgress && Boolean(turnId) && message.turn_id === turnId}
        showExternalNotice={message.id === firstExternalUserMessageId}
        importedThroughProgram={message.id === imported?.through_message_id ? imported.program : undefined}
      />
    );
  });
}
