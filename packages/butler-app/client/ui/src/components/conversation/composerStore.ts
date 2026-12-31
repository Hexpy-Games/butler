import type {
  FormEvent,
} from "react";
import { flushSync } from "react-dom";
import { create } from "zustand";
import type { ComposerKeyEvent, KeyboardEventLike } from "./hooks/composerEventTypes";
import { writeCachedComposerDraft } from "@/app/composerDraftCache.ts";
import type { ComposerStore } from "./composerStoreContract";
import { messageContentText } from "@/app/messageContent";
import { NO_BLOCKED_ATTACHMENTS } from "./composerImagePolicy";

const noop = () => {};
const noopAsync = async () => {};
const noopSubmit = (event: FormEvent<HTMLFormElement> | KeyboardEventLike) => {
  event.preventDefault();
};
const noopKeyDown = (_event: ComposerKeyEvent) => {};

export const useComposerStore = create<ComposerStore>((set, get) => ({
  workspaceMode: "local",
  computerId: "",
  setComputerId: (computerId) => set({ computerId }),
  setWorkspaceMode: (workspaceMode) => set({ workspaceMode }),
  draftRevision: 0,
  draftSessionId: "draft:chat",
  activateDraftSession: (draftSessionId, text, contentParts, quotes = []) => {
    const current = get();
    const draftRevision = current.draftRevision + 1;
    const computerId = draftSessionId === current.draftSessionId ? current.computerId : "";
    const revisingProposal = draftSessionId === current.draftSessionId ? current.revisingProposal : null;
    set({ draftRevision, draftSessionId, text, contentParts, quotes, workspaceMode: "local", computerId, revisingProposal });
    return draftRevision;
  },
  restoreDraftSession: ({ revision, sessionId, text, contentParts, quotes = [] }) => {
    const state = get();
    if (state.draftRevision !== revision || state.draftSessionId !== sessionId) {
      return false;
    }
    set({ text, contentParts, quotes });
    return true;
  },
  engaged: false,
  setEngaged: (engaged) => set({ engaged }),
  text: "",
  quotes: [],
  addQuotes: (quotes) => get().setQuotes([...get().quotes, ...quotes]),
  removeQuote: (index) => get().setQuotes(get().quotes.filter((_, position) => position !== index)),
  setQuotes: (quotes) => {
    const state = get();
    set({ draftRevision: state.draftRevision + 1, quotes });
    writeCachedComposerDraft(state.draftSessionId, state.text, state.contentParts, undefined, quotes);
  },
  contentParts: undefined,
  insertSessionReference: null,
  appendDraftText: null,
  setContentParts: (content) => {
    const state = get();
    const text = messageContentText(content);
    const { quotes: _quotes, ...parts } = content;
    const contentParts = parts.parts.some(part => part.type !== "text") ? parts : undefined;
    set({ draftRevision: state.draftRevision + 1, text, contentParts });
    writeCachedComposerDraft(state.draftSessionId, text, contentParts, undefined, state.quotes);
  },
  setText: (text) => {
    const state = get();
    set({ draftRevision: state.draftRevision + 1, text, contentParts: undefined });
    writeCachedComposerDraft(state.draftSessionId, text, undefined, undefined, state.quotes);
  },
  setIsComposing: noop,
  large: false,
  textAreaRef: null,
  fileInputRef: null,
  attachments: [],
  setAttachments: noop,
  removeAttachment: (id) =>
    get().setAttachments((current) =>
      current.filter((attachment) => attachment.id !== id),
    ),
  blockedAttachments: NO_BLOCKED_ATTACHMENTS,
  pickerKind: "files",
  uploadingCount: 0,
  addFiles: noop,
  addProjectDocument: noopAsync,
  modelMenuOpen: false,
  setModelMenuOpen: (modelMenuOpen) => set({ modelMenuOpen }),
  accessMenuOpen: false,
  setAccessMenuOpen: (accessMenuOpen) => set({ accessMenuOpen }),
  contextPopoverOpen: false,
  setContextPopoverOpen: (contextPopoverOpen) => set({ contextPopoverOpen }),
  accessMode: "ask_except_reads",
  planMode: false,
  planModeAvailable: true,
  planModeBlocked: false,
  revisingProposal: null,
  setRevisingProposal: (revisingProposal) => set({ revisingProposal }),
  model: "",
  modelState: "loading",
  modelSubstituted: false,
  reasoning: "medium",
  context: null,
  models: [],
  activeModel: null,
  availableReasoning: ["none"],
  popoverThemeClass: "",
  isSending: false,
  activeTurn: false,
  canStop: false,
  canSend: false,
  workers: [],
  submit: noopSubmit,
  handleKeyDown: noopKeyDown,
  focusDraftFromComposerChrome: noop,
  handleAccessModeChange: noop,
  handlePlanModeChange: noop,
  handleModelChoice: noop,
  handleReasoningChange: noop,
  onStop: noop,
  openAttachmentPicker: (pickerKind = "files") => {
    // Render the picker's accept filter before the native dialog opens.
    flushSync(() => set({ pickerKind }));
    get().fileInputRef?.current?.click();
  },
  setSnapshot: (snapshot) => set(snapshot),
}));
