import type {
  Dispatch,
  FormEvent,
  PointerEvent as ReactPointerEvent,
  RefObject,
  SetStateAction,
} from "react";
import type {
  AccessMode,
  AppModelSummary,
  ComposerModelState,
  ContextDetailsView,
  ProjectDashboardDocument,
  ReasoningEffort,
  WorkerActivitySummary,
} from "@/app/types.ts";
import type { KeyboardEventLike } from "./hooks/composerEventTypes";
import type { ComposerAttachment } from "./hooks/useFileAttachments";
import type { MessageContent, MessageQuote } from "@/app/messageContent";
import type { AttachmentPickerKind, ImageRefusal } from "./composerImagePolicy";

type AttachmentSetter = Dispatch<SetStateAction<ComposerAttachment[]>>;

export interface ComposerStore {
  workspaceMode: "local" | "worktree";
  computerId: string;
  setComputerId: (computerId: string) => void;
  setWorkspaceMode: (mode: "local" | "worktree") => void;
  draftRevision: number;
  draftSessionId: string;
  activateDraftSession: (sessionId: string, text: string, contentParts?: MessageContent, quotes?: MessageQuote[]) => number;
  restoreDraftSession: (input: {
    revision: number;
    sessionId: string;
    text: string;
    contentParts?: MessageContent;
    quotes?: MessageQuote[];
  }) => boolean;
  engaged: boolean;
  setEngaged: (engaged: boolean) => void;
  text: string;
  quotes: MessageQuote[];
  addQuotes: (quotes: MessageQuote[]) => void;
  removeQuote: (index: number) => void;
  setQuotes: (quotes: MessageQuote[]) => void;
  contentParts?: MessageContent;
  setContentParts: (content: MessageContent) => void;
  insertSessionReference: ((reference: { sessionId: string; titleSnapshot: string }) => void) | null;
  /** Appends text at the end of the draft and focuses it there (registered by the editor). */
  appendDraftText: ((text: string) => void) | null;
  setText: (text: string) => void;
  setIsComposing: (value: boolean) => void;
  large: boolean;
  textAreaRef: RefObject<HTMLElement | null> | null;
  fileInputRef: RefObject<HTMLInputElement | null> | null;
  attachments: ComposerAttachment[];
  setAttachments: AttachmentSetter;
  removeAttachment: (id: string) => void;
  /** Attached images the selected model refuses; kept, but they block send. */
  blockedAttachments: ReadonlyMap<string, ImageRefusal>;
  pickerKind: AttachmentPickerKind;
  uploadingCount: number;
  addFiles: (files: FileList | null) => void;
  addProjectDocument: (document: ProjectDashboardDocument, topic?: string) => Promise<void>;
  modelMenuOpen: boolean;
  setModelMenuOpen: (open: boolean) => void;
  accessMenuOpen: boolean;
  setAccessMenuOpen: (open: boolean) => void;
  contextPopoverOpen: boolean;
  setContextPopoverOpen: (open: boolean) => void;
  accessMode: AccessMode;
  planMode: boolean;
  planModeAvailable: boolean;
  /** The chat stores plan mode on where it is unavailable. */
  planModeBlocked: boolean;
  /** The proposal whose changes are being written, in the open chat. */
  revisingProposal: { messageId: string; title: string } | null;
  setRevisingProposal: (proposal: ComposerStore["revisingProposal"]) => void;
  model: string;
  modelState: ComposerModelState;
  /** The shown model stands in for one the agent would otherwise try to run. */
  modelSubstituted: boolean;
  reasoning: ReasoningEffort;
  context: ContextDetailsView | null | undefined;
  models: AppModelSummary[];
  activeModel: AppModelSummary | null;
  availableReasoning: string[];
  popoverThemeClass: string;
  isSending: boolean;
  activeTurn: boolean;
  canStop: boolean;
  canSend: boolean;
  workers: WorkerActivitySummary[];
  submit: (event: FormEvent<HTMLFormElement> | KeyboardEventLike) => void;
  handleKeyDown: (event: import("./hooks/composerEventTypes").ComposerKeyEvent) => void;
  focusDraftFromComposerChrome: (
    event: ReactPointerEvent<HTMLFormElement>,
  ) => void;
  handleAccessModeChange: (mode: AccessMode) => void;
  handlePlanModeChange: (checked: boolean) => void;
  handleModelChoice: (model: AppModelSummary) => void;
  handleReasoningChange: (effort: ReasoningEffort) => void;
  onStop: () => void;
  openAttachmentPicker: (kind?: AttachmentPickerKind) => void;
  setSnapshot: (snapshot: Partial<ComposerStore>) => void;
}
