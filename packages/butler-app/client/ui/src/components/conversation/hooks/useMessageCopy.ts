import { useCallback, useEffect, useRef, useState } from "react";
import { appCopy } from "@/app/copy";
import { notifyError } from "@/app/notifications";
import type { MessageRecord } from "@/app/types";

import { parseAnswerBlocks, reportBlock } from "../../../../../../../butler-protocol/src/answer-blocks-parse";
import { toMarkdown } from "../../../../../../../butler-protocol/src/answer-blocks-markdown";

import { gatewayImageSource } from "@/app/messageFileUrls";
import { readRange } from "../../markdown/mathSelection";

export async function copySelection(text?: string) {
  try {
    const selection = window.getSelection();
    const selected = text ?? (selection?.rangeCount && !selection.isCollapsed
      ? readRange(selection.getRangeAt(0)).text : "");
    if (selected) await navigator.clipboard.writeText(selected);
  } catch (error) {
    notifyError(error, appCopy.interfacePanels.copyFailed);
  }
}

function messageMarkdown(message: MessageRecord): string {
  if (reportBlock(message.answer_blocks)) return message.text;
  const blocks = (message.answer_blocks ?? []).flatMap(set => {
    const spec = parseAnswerBlocks(set.spec);
    return spec ? [toMarkdown(spec, gatewayImageSource)] : [];
  });
  return [message.text, ...blocks].filter(Boolean).join("\n\n");
}

export function useMessageCopy() {
  const copyResetRef = useRef<number | null>(null);
  const [copiedMessageId, setCopiedMessageId] = useState<string | null>(null);
  useEffect(() => {
    return () => {
      if (copyResetRef.current) window.clearTimeout(copyResetRef.current);
    };
  }, []);

  const copyAssistantMessage = useCallback(async (message: MessageRecord) => {
    try {
      await navigator.clipboard.writeText(messageMarkdown(message));
      setCopiedMessageId(message.id);
      if (copyResetRef.current) window.clearTimeout(copyResetRef.current);
      copyResetRef.current = window.setTimeout(
        () => setCopiedMessageId(null),
        2000,
      );
    } catch (error) {
      notifyError(error, appCopy.interfacePanels.copyFailed, { id: `copy-${message.id}` });
    }
  }, []);

  const copyMessage = useCallback(async (message: MessageRecord) => {
    try {
      await navigator.clipboard.writeText(messageMarkdown(message));
    } catch (error) {
      notifyError(error, appCopy.interfacePanels.copyFailed, { id: `copy-context-${message.id}` });
    }
  }, []);

  return { copiedMessageId, copyAssistantMessage, copyMessage };
}
