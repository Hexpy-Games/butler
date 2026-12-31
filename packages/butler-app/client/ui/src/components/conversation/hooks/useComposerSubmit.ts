import { clearElementDraft, useElementDraft } from "../../browser/browserElements";
import { useCallback, useRef } from "react";
import type { FormEvent } from "react";
import type {
  AccessMode,
  ComposerControls,
  ReasoningEffort,
} from "@/app/types.ts";
import type { KeyboardEventLike } from "./composerEventTypes";
import { captureContent } from "../../browser/captureContent";
import { useBrowserState } from "../../browser/browserBridge";
import { useRightSlot } from "../../file-viewer/useRightSlot";
import type { MessageContent } from "@/app/messageContent";
import { composerControlsForSubmit } from "./composerSubmitControls";
import type { ComposerAttachment } from "./useFileAttachments";
import { useComposerStore } from "../composerStore";
import { useVoiceStore } from "../../voice/voiceStore";
import { useButlerStore } from "@/app/store.ts";
import { useMessageNavigation } from "@/app/messageNavigation";
import { activeComputerUnreachable } from "./useActiveComputerUnreachable";
import { recordSendOrigin } from "@/butler-ds";
import { readLocalComposerDraft, writeCachedComposerDraft } from "@/app/composerDraftCache";

interface UseComposerSubmitProps {
  computerSendDisabled?: boolean;
  text: string;
  readText?: () => string;
  setText: (text: string) => void;
  attachments: ComposerAttachment[];
  setAttachments: (attachments: ComposerAttachment[]) => void;
  isSending: boolean;
  activeTurn: boolean;
  uploadingCount: number;
  model: string;
  reasoning: ReasoningEffort;
  accessMode: AccessMode;
  planMode: boolean;
  controlsTouched: boolean;
  setModelMenuOpen: (open: boolean) => void;
  setAccessMenuOpen: (open: boolean) => void;
  onSend: (text: string, controls: ComposerControls) => void;
}

export function useComposerSubmit({
  computerSendDisabled,
  text,
  readText,
  setText,
  attachments,
  setAttachments,
  isSending,
  activeTurn,
  uploadingCount,
  model,
  reasoning,
  accessMode,
  planMode,
  controlsTouched,
  setModelMenuOpen,
  setAccessMenuOpen,
  onSend,
}: UseComposerSubmitProps) {
  const inFlight = useRef<object | null>(null);
  const slotSessionId = useComposerStore((state) => state.draftSessionId);
  const rightSlot = useRightSlot(slotSessionId);
  return useCallback(
    (event: FormEvent<HTMLFormElement> | KeyboardEventLike) => {
      event.preventDefault();
      if (useVoiceStore.getState().jobs.has(useComposerStore.getState().draftSessionId)) return;
      if (useButlerStore.getState().liveConnectionLost) return;
      if (computerSendDisabled || activeComputerUnreachable()) return;
      const draftText = readText?.() ?? text;
      const value = draftText.trim();
      const elementDraft = useElementDraft.getState();
      const elements = elementDraft.session === useComposerStore.getState().draftSessionId ? elementDraft.items : [];
      if (
        inFlight.current !== null ||
        (!value && attachments.length === 0 && elements.length === 0) ||
        useComposerStore.getState().blockedAttachments.size > 0 ||
        (isSending && !activeTurn) ||
        uploadingCount > 0
      ) {
        return;
      }
      const submitted = useComposerStore.getState();
      const revision = submitted.draftRevision;
      const sessionId = submitted.draftSessionId;
      const contentParts = captureContent(submitted.contentParts, draftText, elements);
      let messageContent: MessageContent | undefined = contentParts;
      if (rightSlot === "browser" && slotSessionId === sessionId) {
        const { activeId, tabs } = useBrowserState.getState();
        const tab = tabs.find((tab) => tab.id === activeId && tab.owner === `conversation:${sessionId}`);
        if (tab?.url) {
          messageContent = {
            ...(messageContent ?? { version: 1, parts: [{ type: "text", text: draftText }] }),
            browser_view: { tab: tab.id, url: tab.url, title: tab.title },
          };
        }
      }
      if (submitted.quotes.length) {
        messageContent = {
          ...(messageContent ?? { version: 1, parts: [{ type: "text", text: draftText }] }),
          quotes: submitted.quotes,
        };
      }
      setModelMenuOpen(false);
      setAccessMenuOpen(false);
      // The sent bubble flies from where the text sat (DS send flight).
      // A sent message appears in the latest conversation.
      useMessageNavigation.setState({ page: null });
      recordSendOrigin(submitted.textAreaRef?.current);
      const token = {};
      inFlight.current = token;
      const release = () => { if (inFlight.current === token) inFlight.current = null; };
      void Promise.resolve(onSend(draftText, { ...composerControlsForSubmit({
        model,
        reasoning,
        accessMode,
        planMode,
        controlsTouched,
        planModeBlocked: submitted.planModeBlocked,
        activeTurn,
        attachments: [...attachments, ...elements.map(item => ({ file: item.file }))],
      }), contentParts: messageContent, workspaceMode: submitted.workspaceMode, computerId: submitted.computerId, onRejected: (targetSessionId) => {
        release();
        const current = useComposerStore.getState();
        if (targetSessionId === sessionId || current.draftSessionId !== targetSessionId || current.text || current.quotes.length) return;
        if (contentParts) current.setContentParts(contentParts);
        else current.setText(draftText);
        current.setQuotes(submitted.quotes);
        if (!current.attachments.length) current.setAttachments(attachments);
      }, onAccepted: () => {
        void clearElementDraft(sessionId, elements);
        const current = useComposerStore.getState();
        if (current.draftSessionId === sessionId && current.draftRevision === revision) {
          current.setWorkspaceMode("local");
          current.setComputerId("");
          setText("");
          current.setQuotes([]);
          if (current.attachments === attachments) setAttachments([]);
        } else if (current.draftSessionId !== sessionId) {
          // Session creation changes the active ID before the send is acknowledged.
          // Only clear the submitted cache, never the newly active editor.
          const cached = readLocalComposerDraft(sessionId);
          if (cached?.text === draftText &&
              JSON.stringify(cached.content_parts) === JSON.stringify(submitted.contentParts) &&
              JSON.stringify(cached.quotes ?? []) === JSON.stringify(submitted.quotes)) {
            writeCachedComposerDraft(sessionId, "", undefined, undefined, []);
          }
        }
        release();
      } })).finally(release);
    },
    [
      computerSendDisabled,
      readText,
      rightSlot,
      slotSessionId,
      text,
      attachments,
      isSending,
      activeTurn,
      uploadingCount,
      setText,
      setAttachments,
      setModelMenuOpen,
      setAccessMenuOpen,
      onSend,
      model,
      reasoning,
      accessMode,
      planMode,
      controlsTouched,
    ],
  );
}
