import { createContext, useContext, useRef, useState, type ReactNode, type Dispatch, type SetStateAction, type MutableRefObject } from "react";
import type { MessageFileRef } from "@/app/types.ts";
import type { EpicDetail } from "@/app/canonApi.ts";

export type EpicTextField = "title" | "description";
export type InlineDraft = { field: EpicTextField; value: string; base: EpicDetail; revision: number; current?: EpicDetail;
  /** Gives the text typed in the rich editor since `value`; as costly as the text is long. */ read?: () => string };
export const draftText = (draft: InlineDraft) => draft.read ? draft.read() : draft.value;
type DraftState = [InlineDraft | null, Dispatch<SetStateAction<InlineDraft | null>>];
type UploadState = { pendingFile: File | null; files: MessageFileRef[] };
type Insert = MutableRefObject<((markdown: string) => void) | null>;
const UploadContext = createContext<[UploadState, Dispatch<SetStateAction<UploadState>>, Insert] | null>(null);
const DraftContext = createContext<DraftState | null>(null);

/** ConversationShell remounts its aside on a layout flip; the conversation keeps the draft. Another `scope` starts empty. */
export function CanonInlineDraftProvider({ children, scope }: { children: ReactNode; scope?: string }) {
  const parent = useContext(DraftContext);
  const state = useState<InlineDraft | null>(null);
  const uploads = useState<UploadState>({ pendingFile: null, files: [] });
  // An upload may finish after the pane remounted: it goes into the editor mounted then.
  const insertRef: Insert = useRef(null);
  const [shownScope, setShownScope] = useState(scope);
  if (shownScope !== scope) {
    setShownScope(scope);
    state[1](null);
    uploads[1]({ pendingFile: null, files: [] });
  }
  if (parent) return children;
  return <DraftContext.Provider value={state}><UploadContext.Provider value={[...uploads, insertRef]}>{children}</UploadContext.Provider></DraftContext.Provider>;
}

export function useCanonInlineDraft(): DraftState {
  const shared = useContext(DraftContext);
  const local = useState<InlineDraft | null>(null);
  return shared ?? local;
}

export function useCanonInlineUploads() {
  const shared = useContext(UploadContext);
  const local = useState<UploadState>({ pendingFile: null, files: [] });
  const insertRef: Insert = useRef(null);
  return shared ?? [...local, insertRef] as const;
}
