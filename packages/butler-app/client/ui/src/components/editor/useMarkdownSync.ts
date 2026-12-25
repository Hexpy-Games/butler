import { useEffect, useRef } from "react";
import { $getRoot, $getSelection, $isRangeSelection, COMMAND_PRIORITY_HIGH, HISTORIC_TAG, KEY_ENTER_COMMAND, KEY_ESCAPE_COMMAND, mergeRegister, PASTE_COMMAND,
  type LexicalEditor } from "lexical";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { useLexicalEditable } from "@lexical/react/useLexicalEditable";
import { $isCodeNode } from "@lexical/code-core";
import { afterComposition } from "../conversation/editor/composition";
import { registerDocumentEditing } from "../documents/documentEditing";
import { $insertMarkdown, $isBlankDocument, exportDocument, importDocument, markAllChanged, markDocumentChanges, type MarkdownSource } from "../documents/documentMarkdown";
import type { MarkdownEditorProps as Props } from "./MarkdownEditor.tsx";

/** Markdown in and out of the editor, as DocumentBody does it. */
export function useMarkdownSync({ value, onEdit, disabled, onEditor, insertRef, focusRef, onSave, onCancel }: Props) {
  const [editor] = useLexicalComposerContext();
  const source = useRef<MarkdownSource>({ nodes: new Map(), prefix: "", suffix: "", references: "", settled: new Map() });
  const edit = useRef(onEdit);
  edit.current = onEdit;
  useFieldKeys(editor, onSave, onCancel);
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
  useEffect(() => registerCaretRoom(editor), [editor]);
  useEffect(() => editor.setEditable(!disabled), [editor, disabled]);
  const editable = useLexicalEditable();
  const waiting = useRef(false);
  useEffect(() => {
    if (!focusRef) return;
    // A request made while the editor is disabled waits until it is editable.
    const focus = () => {
      waiting.current = !editable;
      if (editable) editor.focus(undefined, { defaultSelection: "rootStart" });
    };
    if (waiting.current) focus();
    focusRef.current = focus;
    return () => { focusRef.current = null; };
  }, [editor, editable, focusRef]);
  useEffect(() => { onEditor(editor); return () => onEditor(null); }, [editor, onEditor]);
  useEffect(() => {
    // An upload can finish while an IME composes.
    const insert = (markdown: string) => afterComposition(editor, () => {
      editor.update(() => {
        if (!$isRangeSelection($getSelection())) $getRoot().selectEnd();
        $insertMarkdown(markdown);
      });
      editor.focus();
    });
    insertRef.current = insert;
    // Two editors are mounted for a moment while a pane changes its layout.
    return () => { if (insertRef.current === insert) insertRef.current = null; };
  }, [editor, insertRef]);
}

/** Save and cancel keys of a host that has them. */
function useFieldKeys(editor: LexicalEditor, onSave?: () => void, onCancel?: () => void) {
  const keys = useRef({ onSave, onCancel });
  keys.current = { onSave, onCancel };
  useEffect(() => mergeRegister(
    editor.registerCommand(KEY_ENTER_COMMAND, event => {
      const { onSave } = keys.current;
      if (!onSave || !event || !(event.metaKey || event.ctrlKey)) return false;
      event.preventDefault();
      onSave();
      return true;
    }, COMMAND_PRIORITY_HIGH),
    // Unhandled, the rich text plugin blurs the editor on Escape.
    editor.registerCommand(KEY_ESCAPE_COMMAND, event => {
      const { onCancel } = keys.current;
      if (!onCancel) return false;
      event.preventDefault();
      event.stopPropagation();
      onCancel();
      return true;
    }, COMMAND_PRIORITY_HIGH),
  ), [editor]);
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

/** Lexical scrolls the caret to the very edge of its scroller, under the edge fade; the scroller's scroll padding says how far from the edge it stays. */
function registerCaretRoom(editor: LexicalEditor) {
  return editor.registerUpdateListener(() => {
    const root = editor.getRootElement(), selection = window.getSelection();
    const scroller = root?.closest<HTMLElement>("[data-scroll-fade]");
    if (!root || !scroller || document.activeElement !== root || !selection?.isCollapsed || !selection.rangeCount) return;
    const { startContainer } = selection.getRangeAt(0);
    // An empty block has no caret box of its own; its only child is a line break.
    const empty = startContainer instanceof Element && startContainer.childNodes.length === 1 && startContainer.firstChild instanceof HTMLBRElement;
    const line = selection.getRangeAt(0).getClientRects()[0] ?? (empty ? startContainer.getBoundingClientRect() : undefined);
    if (!line) return;
    const box = scroller.getBoundingClientRect(), style = getComputedStyle(scroller);
    const above = box.top + parseFloat(style.scrollPaddingTop) - line.top, below = line.bottom - (box.bottom - parseFloat(style.scrollPaddingBottom));
    if (below > 0) scroller.scrollTop += below;
    else if (above > 0) scroller.scrollTop -= above;
  });
}
