import type { MessageQuote } from "@/app/messageContent";
import { composerDraftSnapshot, normalizeComposerDraft, readCachedComposerDraft, writeCachedComposerDraft } from "@/app/composerDraftCache";
import { appCopy } from "@/app/copy";
import { notifyStatus } from "@/app/notifications";
import type { MessageRecord } from "@/app/types";
import { isAssistantFailureNoticeMessage } from "@/app/utils";
import { readRange } from "../markdown/mathSelection";
import { mutate } from "../browser/browserElements";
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

export function quoteIntoConversation(sessionId: string, quote: MessageQuote): Promise<boolean> {
  return mutate(sessionId, async () => {
    const draft = await readCachedComposerDraft(sessionId);
    const composer = useComposerStore.getState();
    const active = composer.draftSessionId === sessionId;
    const text = active ? composer.text : draft?.text ?? "";
    const parts = active ? composer.contentParts : draft?.content_parts;
    const quotes = [...((active ? composer.quotes : draft?.quotes) ?? []), quote];
    const element_attachments = draft?.element_attachments;
    if (active) {
      const snapshot = { ...composerDraftSnapshot(sessionId, text, undefined, parts), element_attachments, quotes };
      if (normalizeComposerDraft(snapshot, sessionId)) {
        quoteIntoComposer([quote]);
        return true;
      }
    } else if (writeCachedComposerDraft(sessionId, text, parts, element_attachments, quotes)) {
      return true;
    }
    notifyStatus(appCopy.conversation.quotes.tooLong, { tone: "error" });
    return false;
  });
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
