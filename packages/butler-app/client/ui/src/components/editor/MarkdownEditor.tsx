import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useSyncExternalStore, type MutableRefObject, type ReactNode } from "react";
import { $getRoot, $getSelection, $isRangeSelection, COMMAND_PRIORITY_HIGH, HISTORIC_TAG, mergeRegister, PASTE_COMMAND, type LexicalEditor } from "lexical";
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
import { $isCodeNode } from "@lexical/code-core";
import type { MessageFileRef } from "@/app/types.ts";
import { DocumentEditor, documentEditorClasses, Textarea, Typo } from "@/butler-ds";
import type { useEpicAttachments } from "../canon/useEpicAttachments.tsx";
import { afterComposition, isComposerComposing, subscribeComposing } from "../conversation/editor/composition";
import { DOCUMENT_THEME, DOCUMENT_TRANSFORMERS, TEXT_NODES, registerDocumentEditing } from "../documents/documentEditing";
import { $insertMarkdown, $isBlankDocument, exportDocument, importDocument, markAllChanged, markDocumentChanges, type MarkdownSource } from "../documents/documentMarkdown";
import { EditorFiles, InlineImageNode, RawMarkdownView } from "../documents/DocumentNodes";
import { BlockSlashMenu } from "./BlockSlashMenu.tsx";

type Insert = MutableRefObject<((markdown: string) => void) | null>;

interface Props {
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
}

/** A Markdown field. `value` is read once: callers remount it by `key` when they replace the text or change `source`. */
export function MarkdownEditor(props: Props) {
  return props.source ? <SourceEditor {...props} /> : <RichEditor {...props} />;
}

function RichEditor(props: Props) {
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

/** Markdown in and out of the editor, as DocumentBody does it. */
function Sync({ value, onEdit, disabled, onEditor, insertRef }: Props) {
  const [editor] = useLexicalComposerContext();
  const source = useRef<MarkdownSource>({ nodes: new Map(), prefix: "", suffix: "", references: "", settled: new Map() });
  const edit = useRef(onEdit);
  edit.current = onEdit;
  // Registering a transform marks its nodes as changed: every plugin that does so mounts before the load, and so does the history.
  useEffect(() => registerDocumentEditing(editor), [editor]);
  useEffect(() => {
    editor.update(() => { source.current = importDocument(value); }, { tag: "document-load", discrete: true });
  // The value is loaded once; a replaced text remounts the editor.
  }, [editor]);
  useEffect(() => {
    const read = () => editor.getEditorState().read(() => exportDocument(source.current));
    return editor.registerUpdateListener(({ editorState, tags, dirtyElements, dirtyLeaves }) => {
      if (tags.has("document-load") || (!dirtyElements.size && !dirtyLeaves.size)) return;
      editorState.read(() => {
        markDocumentChanges(source.current, [...dirtyLeaves, ...[...dirtyElements].filter(([, intentional]) => intentional).map(([key]) => key)]);
        if (tags.has(HISTORIC_TAG)) markAllChanged(source.current);
        edit.current(read, $isBlankDocument());
      });
    });
  }, [editor]);
  useEffect(() => registerMarkdownPaste(editor), [editor]);
  useEffect(() => editor.setEditable(!disabled), [editor, disabled]);
  useEffect(() => { onEditor(editor); return () => onEditor(null); }, [editor, onEditor]);
  useEffect(() => {
    // An upload can finish while an IME composes.
    insertRef.current = markdown => afterComposition(editor, () => {
      editor.update(() => {
        if (!$isRangeSelection($getSelection())) $getRoot().selectEnd();
        $insertMarkdown(markdown);
      });
      editor.focus();
    });
    return () => { insertRef.current = null; };
  }, [editor, insertRef]);
  return null;
}

/** A clipboard of plain text alone is Markdown, as it was in the plain field. */
function registerMarkdownPaste(editor: LexicalEditor) {
  return editor.registerCommand(PASTE_COMMAND, event => {
    const data = event instanceof ClipboardEvent ? event.clipboardData : null;
    if (!data || !data.types.includes("text/plain") || data.types.includes("text/html")
      || data.types.includes("application/x-lexical-editor") || data.files.length) return false;
    const selection = $getSelection();
    if (!$isRangeSelection(selection) || $isCodeNode(selection.anchor.getNode().getTopLevelElement())) return false;
    const text = data.getData("text/plain");
    if (!text.trim()) return false;
    event.preventDefault();
    $insertMarkdown(text, selection);
    return true;
  }, COMMAND_PRIORITY_HIGH);
}

function SourceEditor({ value, onChange, label, placeholder, disabled, drop, insertRef }: Props) {
  // The textarea, once it has had a caret.
  const field = useRef<HTMLTextAreaElement | null>(null);
  const caret = useRef<number | null>(null);
  useEffect(() => {
    insertRef.current = markdown => {
      const start = field.current?.selectionStart ?? value.length, end = field.current?.selectionEnd ?? value.length;
      caret.current = start + markdown.length;
      onChange(value.slice(0, start) + markdown + value.slice(end));
    };
    return () => { insertRef.current = null; };
  }, [value, onChange, insertRef]);
  useLayoutEffect(() => {
    const position = caret.current;
    if (position === null || !field.current) return;
    caret.current = null;
    field.current.focus();
    field.current.setSelectionRange(position, position);
  }, [value]);
  return <Textarea autoGrow aria-label={label} placeholder={placeholder} disabled={disabled} value={value}
    onSelect={event => { field.current = event.currentTarget; }} onChange={event => onChange(event.target.value)} {...drop} />;
}
