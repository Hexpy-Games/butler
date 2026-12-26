import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useSyncExternalStore, type MutableRefObject, type ReactNode } from "react";
import { mergeRegister, type LexicalEditor } from "lexical";
import { LexicalComposer } from "@lexical/react/LexicalComposer";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { RichTextPlugin } from "@lexical/react/LexicalRichTextPlugin";
import { ContentEditable } from "@lexical/react/LexicalContentEditable";
import { LexicalErrorBoundary } from "@lexical/react/LexicalErrorBoundary";
import { HistoryPlugin } from "@lexical/react/LexicalHistoryPlugin";
import { ListPlugin } from "@lexical/react/LexicalListPlugin";
import { CheckListPlugin } from "@lexical/react/LexicalCheckListPlugin";
import { LinkPlugin } from "@lexical/react/LexicalLinkPlugin";
import { MarkdownShortcutPlugin } from "@lexical/react/LexicalMarkdownShortcutPlugin";
import type { MessageFileRef } from "@/app/types.ts";
import { DocumentEditor, documentEditorClasses, Textarea, Typo } from "@/butler-ds";
import type { useEpicAttachments } from "../canon/useEpicAttachments.tsx";
import { isComposerComposing, subscribeComposing } from "../conversation/editor/composition";
import { DOCUMENT_THEME, DOCUMENT_TRANSFORMERS, TEXT_NODES } from "../documents/documentEditing";
import { EditorFiles, InlineImageNode, RawMarkdownView } from "../documents/DocumentNodes";
import { BlockSlashMenu } from "./BlockSlashMenu.tsx";
import { useMarkdownSync } from "./useMarkdownSync.ts";

type Insert = MutableRefObject<((markdown: string) => void) | null>;

export interface MarkdownEditorProps {
  value: string;
  /** The source editor's text changed. */
  onChange: (value: string) => void;
  /** The rich editor changed: `read` gives its Markdown (as costly as the text is long), `blank` whether it holds none. */
  onEdit: (read: () => string, blank: boolean) => void;
  label: string;
  placeholder: string;
  disabled: boolean;
  /** Edit the Markdown itself. */
  source: boolean;
  files: MessageFileRef[];
  refreshFiles: () => Promise<unknown>;
  rawView: (raw: string) => ReactNode;
  drop: ReturnType<typeof useEpicAttachments>["drop"];
  onEditor: (editor: LexicalEditor | null) => void;
  insertRef: Insert;
  /** Filled with a function that focuses the rich editor, now or once it is editable again. */
  focusRef?: MutableRefObject<(() => void) | null>;
  /** Ctrl/Cmd+Enter. */
  onSave?: () => void;
  /** Escape, when no menu of the editor takes it. */
  onCancel?: () => void;
}

/** A Markdown field. `value` is read once: callers remount it by `key` when they replace the text or change `source`. */
export function MarkdownEditor(props: MarkdownEditorProps) {
  return props.source ? <SourceEditor {...props} /> : <RichEditor {...props} />;
}

function RichEditor(props: MarkdownEditorProps) {
  const { label, placeholder, disabled, files, refreshFiles, rawView, drop } = props;
  const editorFiles = useMemo(() => ({ files, refresh: refreshFiles }), [files, refreshFiles]);
  const { dropActive: _dropActive, ...dropTarget } = drop;
  return <EditorFiles.Provider value={editorFiles}><RawMarkdownView.Provider value={rawView}><LexicalComposer initialConfig={{
    namespace: "Markdown", nodes: [...TEXT_NODES, InlineImageNode], theme: DOCUMENT_THEME, editable: !disabled,
    onError: error => { throw error; },
  }}>
    <DocumentEditor title={null} {...dropTarget}>
      <RichTextPlugin ErrorBoundary={LexicalErrorBoundary} contentEditable={<ContentEditable className={documentEditorClasses.root}
        aria-label={label} aria-placeholder={placeholder} placeholder={<Placeholder>{placeholder}</Placeholder>} />} />
    </DocumentEditor>
    <ListPlugin /><CheckListPlugin /><LinkPlugin /><MarkdownShortcutPlugin transformers={DOCUMENT_TRANSFORMERS} />
    <HistoryPlugin />
    <Sync {...props} />
    <BlockSlashMenu />
  </LexicalComposer></RawMarkdownView.Provider></EditorFiles.Provider>;
}

// As in the composer: text an IME is still composing on an empty line is text.
function Placeholder({ children }: { children: string }) {
  const [editor] = useLexicalComposerContext();
  const composing = useSyncExternalStore(
    useCallback((listener: () => void) => mergeRegister(editor.registerUpdateListener(listener), subscribeComposing(editor, listener)), [editor]),
    () => isComposerComposing(editor));
  return composing ? null : <Typo.Text as="div">{children}</Typo.Text>;
}

function Sync(props: MarkdownEditorProps) {
  useMarkdownSync(props);
  return null;
}

function SourceEditor({ value, onChange, label, placeholder, disabled, drop, insertRef, onSave, onCancel }: MarkdownEditorProps) {
  // The textarea, once it has had a caret.
  const field = useRef<HTMLTextAreaElement | null>(null);
  const caret = useRef<number | null>(null);
  useEffect(() => {
    const insert = (markdown: string) => {
      const start = field.current?.selectionStart ?? value.length, end = field.current?.selectionEnd ?? value.length;
      caret.current = start + markdown.length;
      onChange(value.slice(0, start) + markdown + value.slice(end));
    };
    insertRef.current = insert;
    return () => { if (insertRef.current === insert) insertRef.current = null; };
  }, [value, onChange, insertRef]);
  useLayoutEffect(() => {
    const position = caret.current;
    if (position === null || !field.current) return;
    caret.current = null;
    field.current.focus();
    field.current.setSelectionRange(position, position);
  }, [value]);
  return <Textarea autoGrow aria-label={label} placeholder={placeholder} disabled={disabled} value={value}
    onSelect={event => { field.current = event.currentTarget; }} onChange={event => onChange(event.target.value)}
    onKeyDown={event => {
      if (event.nativeEvent.isComposing) return;
      if (event.key === "Escape" && onCancel) { event.preventDefault(); event.stopPropagation(); onCancel(); }
      if (event.key === "Enter" && (event.metaKey || event.ctrlKey) && onSave) { event.preventDefault(); onSave(); }
    }} {...drop} />;
}
