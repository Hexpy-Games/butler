import { useAppLocale } from "@/app/copy.ts";
import type { ReactNode } from "react";
import type { VirtualItem, Virtualizer } from "@tanstack/react-virtual";
import { Copy } from "@/butler-ds";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from "@/butler-ds";
import { isGeneralChat } from "@/app/isGeneralChat";
import { MessageRow, Separator, Stack, Typo } from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import type { MessageRecord } from "@/app/types.ts";
import { isAssistantFailureNoticeMessage } from "@/app/utils.ts";
import { ExternalAgentNotice } from "./ExternalAgentNotice";
import { MessageAvatar } from "./MessageAvatar";
import { UserMessageFooter } from "./UserMessageFooter";
import { isCompactionMessage, visibleSystemMessageText } from "@/app/system-event-message.ts";

interface VirtualMessageRowProps {
  message: MessageRecord;
  virtualRow: VirtualItem;
  topOffset: number;
  rowVirtualizer: Virtualizer<HTMLDivElement, Element>;
  onCopyContextMenuText: (message: MessageRecord) => void;
  entering?: boolean | "delivered";
  showExternalNotice?: boolean;
  importedThroughProgram?: string;
  children: ReactNode;
}

export function VirtualMessageRow({
  message,
  virtualRow,
  topOffset,
  rowVirtualizer,
  onCopyContextMenuText,
  entering = false,
  showExternalNotice = false,
  importedThroughProgram,
  children,
}: VirtualMessageRowProps) {
  useAppLocale();
  const isCompactionEvent = isCompactionMessage(message);

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <MessageRow
          role={message.role}
          bubble={message.role === "assistant" && isGeneralChat(message.chat_id)}
          tone={messageTone(message)}
          footer={
            message.role === "user" || importedThroughProgram ? <Stack gap="sm">
              {message.role === "user" && <Stack gap="xs" cross="end">
                <UserMessageFooter message={message} />
                {showExternalNotice && <ExternalAgentNotice />}
              </Stack>}
              {importedThroughProgram && <Stack gap="xs">
                <Separator />
                <Typo.Caption>{appCopy.interfaceDetails.importedConversationEnd(importedThroughProgram)}</Typo.Caption>
              </Stack>}
            </Stack> : undefined
          }
          compactionEvent={isCompactionEvent}
          entering={entering}
          avatar={
            <MessageAvatar
              role={message.role}
              isCompactionEvent={isCompactionEvent}
            />
          }
          dataTestClass={messageTestClassName(message, isCompactionEvent)}
          index={virtualRow.index}
          rowRef={rowVirtualizer.measureElement}
          offsetY={virtualRow.start + topOffset}
        >
          {children}
        </MessageRow>
      </ContextMenuTrigger>
      <ContextMenuContent>
        <ContextMenuItem onSelect={() => onCopyContextMenuText({ ...message, text: visibleSystemMessageText(message) })}>
          <Copy size="sm" />
          <span>{appCopy.common.copy}</span>
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

function messageTone(message: MessageRecord) {
  if (isAssistantFailureNoticeMessage(message)) return "failed";
  if (message.status === "pending") return "pending";
  return "complete";
}

function messageTestClassName(
  message: MessageRecord,
  isCompactionEvent: boolean,
) {
  return [
    "message",
    message.role,
    isCompactionEvent ? "compaction-event" : "",
    isAssistantFailureNoticeMessage(message) ? "failed" : "",
    message.status === "pending" ? "pending" : "",
  ]
    .filter(Boolean)
    .join(" ");
}
