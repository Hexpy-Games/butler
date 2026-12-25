import { $createRangeSelectionFromDom, $getNodeByKey, $getSelection, $isNodeSelection, $isRangeSelection, $isTextNode, $setSelection,
  COMMAND_PRIORITY_CRITICAL, COMMAND_PRIORITY_HIGH, FORMAT_TEXT_COMMAND, KEY_ARROW_DOWN_COMMAND, KEY_ARROW_UP_COMMAND, KEY_BACKSPACE_COMMAND,
  KEY_DELETE_COMMAND, KEY_DOWN_COMMAND, mergeRegister, type Klass, type LexicalEditor, type LexicalNode, type LexicalNodeReplacement } from "lexical";
import { BOLD_ITALIC_STAR, BOLD_STAR, BOLD_UNDERSCORE, CHECK_LIST, CODE, HEADING, INLINE_CODE, ITALIC_STAR, ITALIC_UNDERSCORE, LINK,
  ORDERED_LIST, QUOTE, STRIKETHROUGH, UNORDERED_LIST } from "@lexical/markdown";
import { HeadingNode, QuoteNode } from "@lexical/rich-text";
import { ListItemNode, ListNode } from "@lexical/list";
import { LinkNode } from "@lexical/link";
import { CodeNode } from "@lexical/code-core";
import { documentEditorClasses } from "@/butler-ds";
import { isComposerComposing, registerComposerComposition } from "../conversation/editor/composition";
import { CodeBlockNode, RawMarkdownNode } from "./DocumentNodes";

export const TEXT_NODES: Array<Klass<LexicalNode> | LexicalNodeReplacement> = [HeadingNode, QuoteNode, ListNode, ListItemNode, LinkNode,
  RawMarkdownNode, CodeBlockNode, { replace: CodeNode, with: (node: CodeNode) => new CodeBlockNode(node.getLanguage()), withKlass: CodeBlockNode }];

export const DOCUMENT_THEME = {
  text: { bold: documentEditorClasses.bold, italic: documentEditorClasses.italic, strikethrough: documentEditorClasses.strike },
  list: { listitemUnchecked: documentEditorClasses.checkItem, listitemChecked: documentEditorClasses.checkItemChecked },
};

/** Typing shortcuts only; loading and saving have their own reader and writer. */
export const DOCUMENT_TRANSFORMERS = [HEADING, QUOTE, CHECK_LIST, UNORDERED_LIST, ORDERED_LIST, CODE, INLINE_CODE, BOLD_ITALIC_STAR, BOLD_STAR,
  BOLD_UNDERSCORE, ITALIC_STAR, ITALIC_UNDERSCORE, STRIKETHROUGH, LINK];

/** The text formats Markdown can write. */
const WRITABLE_FORMATS = ["bold", "italic", "strikethrough", "code"];

export function registerDocumentEditing(editor: LexicalEditor): () => void {
  return mergeRegister(
    registerComposerComposition(editor),
    registerUnitKeys(editor),
    registerKeySelection(editor),
    editor.registerCommand(FORMAT_TEXT_COMMAND, format => !WRITABLE_FORMATS.includes(format), COMMAND_PRIORITY_HIGH),
  );
}

/**
 * The browser reports a moved caret in a later `selectionchange`; a key pressed before that would act on
 * the old selection, so a key starts from the selection the document has now.
 */
function registerKeySelection(editor: LexicalEditor) {
  return editor.registerCommand(KEY_DOWN_COMMAND, () => {
    const current = $getSelection();
    if (!$isRangeSelection(current) || isComposerComposing(editor)) return false;
    const now = $createRangeSelectionFromDom(window.getSelection(), editor);
    // The same points: keep a format picked for the next letter.
    if (!now || (now.anchor.is(current.anchor) && now.focus.is(current.focus))) return false;
    const node = now.anchor.getNode();
    if ($isTextNode(node)) { now.format = node.getFormat(); now.style = node.getStyle(); }
    $setSelection(now);
    return false;
  }, COMMAND_PRIORITY_CRITICAL);
}

function registerUnitKeys(editor: LexicalEditor) {
  const remove = () => {
    const selection = $getSelection(); if (!$isNodeSelection(selection)) return false;
    const nodes = selection.getNodes().filter(node => node instanceof RawMarkdownNode);
    nodes.forEach(node => node.remove()); return nodes.length > 0;
  };
  const move = (event: KeyboardEvent | null, down: boolean) => {
    const selection = $getSelection(); if (!event?.altKey || !$isNodeSelection(selection)) return false;
    const nodes = selection.getNodes(); if (nodes.length !== 1) return false;
    const node = $getNodeByKey(nodes[0]!.getKey()); if (!(node instanceof RawMarkdownNode)) return false;
    const sibling = down ? node.getNextSibling() : node.getPreviousSibling();
    if (sibling) { if (down) sibling.insertAfter(node); else sibling.insertBefore(node); event.preventDefault(); }
    return true;
  };
  const off = [editor.registerCommand(KEY_BACKSPACE_COMMAND, remove, COMMAND_PRIORITY_HIGH), editor.registerCommand(KEY_DELETE_COMMAND, remove, COMMAND_PRIORITY_HIGH),
    editor.registerCommand(KEY_ARROW_UP_COMMAND, event => move(event, false), COMMAND_PRIORITY_HIGH), editor.registerCommand(KEY_ARROW_DOWN_COMMAND, event => move(event, true), COMMAND_PRIORITY_HIGH)];
  return () => off.forEach(unregister => unregister());
}
