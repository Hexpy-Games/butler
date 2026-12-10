import { ConversationRequestPortal, useConversationDecision } from "./ConversationRequestContext.tsx";
import { useRef, useState } from "react";
import { ComposerAdjunctPanels, composerHasAdjunct } from "./ComposerAdjunctPanels";
import { ComposerInputSurface } from "./ComposerInputSurface";
import { useComposerStore } from "./composerStore";
import { useSpaceDrag } from "@/app/space/drag";
import { useComposerControls } from "./hooks/useComposerControls";
import { useComposerDraftSession } from "./hooks/useComposerDraftSession";
import { useFileAttachments } from "./hooks/useFileAttachments";
import { useComposerHandlers } from "./hooks/useComposerHandlers";
import { useComposerQueue } from "./hooks/useComposerQueue";
import { useComposerSession, type ComposerDraftScope } from "./hooks/useComposerSession";
import { useComposerState } from "./hooks/useComposerState";
import { useComposerStoreBridge } from "./hooks/useComposerStoreBridge";
import { usePendingProjectDocumentAttachment } from "./hooks/usePendingProjectDocumentAttachment";
import { useComposerPresentation } from "./hooks/useComposerPresentation";
import { useComposerFileDrop } from "./hooks/useComposerFileDrop";
import { composerImagePolicy } from "./composerImagePolicy";
import { runtimeModels } from "@/app/utils.ts";
import { useReserveHeight } from "./hooks/useReserveHeight";
import { ComposerCard, type WallpaperContentRect } from "@/butler-ds";
import { GitDependencyNotice } from "./GitDependencyNotice";
import { useComposerDecoration } from "./hooks/useComposerDecoration";
interface ComposerProps {
  onWallpaperRect?: (rect: WallpaperContentRect) => void;
  scope?: ComposerDraftScope;
  onReserveChange: (height: number) => void;
  large: boolean;
}
export function Composer({ large, onReserveChange, scope, onWallpaperRect }: ComposerProps) {
  const session = useComposerSession(scope);
  const referenceDragging = useSpaceDrag(state => state.source?.startsWith("s:") ?? false);
  useComposerDraftSession(scope?.draftKey ?? session.activeChatId);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [accessMenuOpen, setAccessMenuOpen] = useState(false);
  const [contextPopoverOpen, setContextPopoverOpen] = useState(false);
  const [isComposing, setIsComposing] = useState(false);
  // The shell needs only the empty/nonempty boundary; the editor owns text.
  useComposerStore((store) => store.text.trim().length > 0);
  const text = useComposerStore.getState().text;
  const setText = useComposerStore((store) => store.setText);
  const textAreaRef = useRef<HTMLElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const controls = useComposerControls(
    session.activeChatId,
    session.modelCatalog,
    session.modelCatalogState,
    session.settings,
  );
  const imagePolicy = composerImagePolicy(
    runtimeModels(session.modelCatalog).find((model) => model.model_ref === controls.model),
  );
  const files = useFileAttachments(scope?.draftKey ?? session.activeChatId, imagePolicy);
  const fileDrop = useComposerFileDrop((nextFiles) => void files.addFiles(nextFiles));
  usePendingProjectDocumentAttachment({
    activeChatId: session.activeChatId,
    clearPendingProjectDocumentAttachment: session.clearPendingProjectDocumentAttachment,
    files,
    pendingProjectDocumentAttachment: session.pendingProjectDocumentAttachment,
  });
  const state = useComposerState(
    session.summary,
    session.turnProgress,
    session.settings,
    session.modelCatalog,
    controls.model,
    controls.modelState,
    text,
    files.attachments,
    session.isActiveChatSending,
    files.uploadingCount,
  );
  const handlers = useComposerHandlers({
    text,
    setText,
    attachments: files.attachments,
    setAttachments: files.setAttachments,
    isSending: session.isActiveChatSending,
    activeTurn: state.activeTurn,
    uploadingCount: files.uploadingCount,
    model: controls.model,
    reasoning: controls.reasoning,
    accessMode: controls.accessMode,
    planMode: controls.planMode,
    setModel: controls.setModel,
    setReasoning: controls.setReasoning,
    setAccessMode: controls.setAccessMode,
    setPlanMode: controls.setPlanMode,
    setModelMenuOpen,
    setAccessMenuOpen,
    persistControls: controls.persistControls,
    composerSelectionTouchedRef: controls.composerSelectionTouchedRef,
    textAreaRef,
    isComposing,
    multilineSendBehavior: session.settings.multiline_send_behavior,
    onSend: session.sendMessage,
  });
  useComposerQueue({
    enabled: !scope,
    activeChatId: session.activeChatId,
    summary: session.summary,
  });
  const { decision, requestSlot, surface } = useConversationDecision(isComposing, !scope);
  const decoration = useComposerDecoration(decision);
  useReserveHeight(wrapRef, onReserveChange, onWallpaperRect);
  useComposerStoreBridge({
    accessMenuOpen,
    contextPopoverOpen,
    controls,
    fileInputRef,
    files,
    handlers,
    isSending: session.isActiveChatSending,
    large,
    modelMenuOpen,
    onStop: session.cancelActiveTurn,
    setAccessMenuOpen,
    setContextPopoverOpen,
    setIsComposing,
    setModelMenuOpen,
    state,
    textAreaRef,
  });
  const presentation = useComposerPresentation({
    activeChatId: session.activeChatId,
    containerRef: wrapRef,
    protectedExpanded: referenceDragging || modelMenuOpen || accessMenuOpen || contextPopoverOpen,
  });
  return (
    <>
    {requestSlot && <ConversationRequestPortal decision={decision} />}
    <ComposerCard
      {...fileDrop}
      {...decoration}
      large={large}
      expanded={Boolean(scope || decision.plan || decision.authority || decision.question) || presentation.expanded}
      floating
      notice={<GitDependencyNotice />}
      adjunct={
        composerHasAdjunct(state.workers.length, state.taskRows.length) ? (
          <ComposerAdjunctPanels showWorkers={state.workers.length > 0}
            taskRows={state.taskRows} taskTurnState={state.taskTurnState} />
        ) : null
      }
      containerRef={wrapRef}
      onPointerDown={handlers.focusDraftFromComposerChrome}
      onPointerDownCapture={presentation.onPointerDownCapture}
      onFocusCapture={presentation.onFocusCapture}
      onBlurCapture={presentation.onBlurCapture}
      onSubmit={requestSlot && !decision.plan?.editingInstruction ? handlers.submit : decision.onSubmit}
    >
      <ComposerInputSurface
        location={handlers.location} fileInputRef={fileInputRef}
        onFiles={(nextFiles) => void files.addFiles(nextFiles)}
        {...surface}
      />
    </ComposerCard></>
  );
}
