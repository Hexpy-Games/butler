import { ClickableLinkPlugin } from "@lexical/react/LexicalClickableLinkPlugin";
import { memo, useEffect, useRef } from "react";
import { $getRoot, $getSelection, HISTORIC_TAG } from "lexical";
import { LexicalComposer } from "@lexical/react/LexicalComposer";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { RichTextPlugin } from "@lexical/react/LexicalRichTextPlugin";
import { ContentEditable } from "@lexical/react/LexicalContentEditable";
import { LexicalErrorBoundary } from "@lexical/react/LexicalErrorBoundary";
import { HistoryPlugin } from "@lexical/react/LexicalHistoryPlugin";
import { ListPlugin } from "@lexical/react/LexicalListPlugin";
import { MarkdownShortcutPlugin } from "@lexical/react/LexicalMarkdownShortcutPlugin";
import { CheckListPlugin } from "@lexical/react/LexicalCheckListPlugin";
import { documentEditorClasses } from "@/butler-ds";
import { appCopy } from "@/app/copy";
import { BlocksNode, ImageNode, DocumentAssets, DocumentOperations } from "./DocumentNodes";
import { DOCUMENT_THEME, DOCUMENT_TRANSFORMERS, TEXT_NODES, registerDocumentEditing } from "./documentEditing";
import { exportDocument, importDocument, markAllChanged, markDocumentChanges, nodeMarkdown, type MarkdownSource } from "./documentMarkdown";
import { DocumentFormat } from "./DocumentFormat";
import type { EditableDocument } from "./documentApi";
import type { DocumentUpdate } from "@/app/documentEvents";
interface Props { doc: EditableDocument; body: string; loadId: number; changed: DocumentUpdate["changed"]; editing: boolean; onDirty: () => void; registerDraft: (read: () => string) => () => void; onBlur: () => void; flush: () => Promise<void> }
export const DocumentBody = memo(function DocumentBody(props: Props) {
  return <DocumentOperations.Provider value={{ id: props.doc.id, flush: props.flush }}><DocumentAssets.Provider value={props.doc.assets ?? []}><LexicalComposer initialConfig={{
    namespace: "Document", nodes: [...TEXT_NODES, BlocksNode, ImageNode],
    theme: DOCUMENT_THEME,
    onError: error => { throw error; },
  }}><RichTextPlugin contentEditable={<ContentEditable className={documentEditorClasses.root} aria-label={appCopy.documents.title} data-document-id={props.doc.id} onBlur={props.onBlur} />} ErrorBoundary={LexicalErrorBoundary} />
    <ListPlugin /><CheckListPlugin /><ClickableLinkPlugin newTab /><MarkdownShortcutPlugin transformers={DOCUMENT_TRANSFORMERS} /><DocumentFormat /><HistoryPlugin /><BodySync {...props} />
  </LexicalComposer></DocumentAssets.Provider></DocumentOperations.Provider>;
});
function BodySync({ body, loadId, changed, editing, onDirty, registerDraft }: Props) {
  const [editor] = useLexicalComposerContext();
  const source = useRef<MarkdownSource>({ nodes: new Map(), prefix: "", suffix: "", references: "", settled: new Map() });
  const current = useRef<string | undefined>(undefined);
  // Registering a transform marks its nodes as changed: every plugin that does so mounts before the load, and so does the history.
  useEffect(() => registerDocumentEditing(editor), [editor]);
  useEffect(() => {
    if (body === current.current) return;
    current.current = body;
    editor.update(() => { const selected = $getSelection() !== null; source.current = importDocument(body, source.current); if (selected) $getRoot().selectEnd(); }, { tag: "document-load", discrete: true });
  // Local keystrokes must never trigger a Markdown reload or move the caret.
  }, [loadId, editor]);
  useEffect(() => registerDraft(() => editor.getEditorState().read(() => {
    const body = exportDocument(source.current); current.current = body; return body;
  })), [editor, registerDraft]);
  useEffect(() => editor.registerUpdateListener(({ editorState, tags, dirtyElements, dirtyLeaves }) => {
    if (tags.has("document-load") || (!dirtyElements.size && !dirtyLeaves.size)) return;
    editorState.read(() => {
      markDocumentChanges(source.current, [...dirtyLeaves, ...[...dirtyElements].filter(([, intentional]) => intentional).map(([key]) => key)]);
      if (tags.has(HISTORIC_TAG)) markAllChanged(source.current);
    });
    onDirty();
  }), [editor, onDirty]);
  const highlighted = useRef<HTMLElement[]>([]);
  useEffect(() => {
    highlighted.current.forEach(element => element.setAttribute("data-butler-editing", "false"));
    highlighted.current = [];
    if (!editing) return;
    editor.getEditorState().read(() => {
      let line = source.current.prefix.split("\n").length;
      for (const node of $getRoot().getChildren()) {
        const original = source.current.nodes.get(node.getKey());
        const raw = original?.raw ?? nodeMarkdown(node), end = line + raw.split("\n").length - 1;
        const active = changed.some(range => range.start_line <= end && range.end_line >= line);
        const element = editor.getElementByKey(node.getKey());
        if (active && element) { element.setAttribute("data-butler-editing", "true"); highlighted.current.push(element); }
        line += (raw + (original?.gap ?? "\n\n")).split("\n").length - 1;
      }
    });
  }, [editor, changed, editing, loadId]);
  return null;
}
