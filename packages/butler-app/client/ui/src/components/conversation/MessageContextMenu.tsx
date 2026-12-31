import { useState, type ReactNode } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import type { MessageQuote } from "@/app/messageContent";
import { visibleSystemMessageText } from "@/app/system-event-message";
import type { MessageRecord } from "@/app/types";
import {
  ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
  Copy, FolderPlus, MessageSquarePlus, Quote,
} from "@/butler-ds";
import { readRange } from "../markdown/mathSelection";
import { useAssistantBranchActions } from "./AssistantBranchActions";
import { BranchDialog } from "./BranchMessageActions";
import { copySelection } from "./hooks/useMessageCopy";
import { quoteIntoComposer, selectedQuotes } from "./quotes";

export function MessageContextMenu({ message, live, copyMessage, children }: {
  message: MessageRecord;
  live?: boolean;
  copyMessage: (message: MessageRecord) => void;
  children: ReactNode;
}) {
  useAppLocale();
  const branch = useAssistantBranchActions(message, live);
  const [mode, setMode] = useState<"topic" | "project" | null>(null);
  const [selection, setSelection] = useState<{ text: string; quotes: MessageQuote[] } | null>(null);
  return <>
    <ContextMenu onOpenChange={open => {
      if (!open) return;
      const selected = window.getSelection();
      setSelection(selected?.rangeCount && !selected.isCollapsed
        ? { text: readRange(selected.getRangeAt(0)).text, quotes: selectedQuotes() } : null);
    }}>
      <ContextMenuTrigger asChild>{children}</ContextMenuTrigger>
      <ContextMenuContent>
        {selection && <>
          {selection.quotes.length > 0 && <ContextMenuItem onSelect={() => window.requestAnimationFrame(() => quoteIntoComposer(selection.quotes))}>
            <Quote size="sm" /><span>{appCopy.conversation.quotes.quote}</span>
          </ContextMenuItem>}
          <ContextMenuItem onSelect={() => void copySelection(selection.text)}>
            <Copy size="sm" /><span>{appCopy.common.copy}</span>
          </ContextMenuItem>
        </>}
        <ContextMenuItem onSelect={() => copyMessage({ ...message, text: visibleSystemMessageText(message) })}>
          <Copy size="sm" /><span>{appCopy.conversation.messageActions.copyMessage}</span>
        </ContextMenuItem>
        {branch && <>
          <ContextMenuItem onSelect={() => setMode("topic")}>
            <MessageSquarePlus size="sm" /><span>{appCopy.interfaceStatus.branchChat}</span>
          </ContextMenuItem>
          <ContextMenuItem onSelect={() => setMode("project")}>
            <FolderPlus size="sm" /><span>{appCopy.interfaceStatus.branchProject}</span>
          </ContextMenuItem>
        </>}
      </ContextMenuContent>
    </ContextMenu>
    {branch && <BranchDialog {...branch} mode={mode} onClose={() => setMode(null)} />}
  </>;
}
