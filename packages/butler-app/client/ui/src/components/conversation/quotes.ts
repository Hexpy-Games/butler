import type { MessageQuote } from "@/app/messageContent";
import type { MessageRecord } from "@/app/types";
import { isAssistantFailureNoticeMessage } from "@/app/utils";
import { readRange } from "../markdown/mathSelection";
import { useComposerStore } from "./composerStore";
import { focusComposer } from "./editor/focusComposer";

export function useQuoteSource(message: MessageRecord): string | undefined {
  const sessionId = useComposerStore(state => state.draftSessionId);
  if (message.chat_id === sessionId &&
    (message.role === "user" || message.role === "assistant") &&
    (!message.status || ["delivered", "completed", "sent"].includes(message.status)) &&
    !message.failure_notice && !isAssistantFailureNoticeMessage(message)) return message.id;
}

export function quoteIntoComposer(quotes: MessageQuote[]) {
  const composer = useComposerStore.getState();
  if (!quotes.length) return;
  composer.addQuotes(quotes);
  composer.setEngaged(true);
  window.requestAnimationFrame(() => focusComposer(composer.textAreaRef?.current));
}

export function selectedQuotes(): MessageQuote[] {
  const selection = window.getSelection();
  if (!selection?.rangeCount || selection.isCollapsed) return [];
  const range = selection.getRangeAt(0);
  const passages = new Map<string, { text: string; pre: Element | null }>();
  for (const element of document.querySelectorAll<HTMLElement>("[data-quote-source]")) {
    if (!range.intersectsNode(element)) continue;
    const part = document.createRange();
    part.selectNodeContents(element);
    if (part.compareBoundaryPoints(Range.START_TO_START, range) < 0) part.setStart(range.startContainer, range.startOffset);
    if (part.compareBoundaryPoints(Range.END_TO_END, range) > 0) part.setEnd(range.endContainer, range.endOffset);
    if (part.collapsed) continue;
    const { text } = readRange(part);
    if (!text.trim()) continue;
    const id = element.dataset.quoteSource!;
    const node = part.commonAncestorContainer;
    const pre = (node instanceof Element ? node : node.parentElement)?.closest("pre") ?? null;
    const previous = passages.get(id);
    passages.set(id, previous ? { text: previous.text + "\n" + text, pre: previous.pre === pre ? pre : null } : { text, pre });
  }
  return Array.from(passages, ([message_id, { text, pre }]) => ({
    source: { kind: "message", message_id },
    text,
    ...(pre ? { code: true } : {}),
  }));
}
