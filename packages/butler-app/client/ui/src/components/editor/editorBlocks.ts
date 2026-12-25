import { useEffect, useState } from "react";
import { $createParagraphNode, $getRoot, $getSelection, $isRangeSelection, type LexicalEditor } from "lexical";
import { $createHeadingNode, $createQuoteNode, $isHeadingNode, $isQuoteNode } from "@lexical/rich-text";
import { $isListNode, INSERT_CHECK_LIST_COMMAND, INSERT_ORDERED_LIST_COMMAND, INSERT_UNORDERED_LIST_COMMAND } from "@lexical/list";
import { $isLinkNode } from "@lexical/link";
import { $isCodeNode } from "@lexical/code-core";
import { $setBlocksType } from "@lexical/selection";
import { CheckList, CodeBlock, Heading1, Heading2, Heading3, ListBullet, ListNumber, Paragraph, Quote } from "@/butler-ds";
import { CodeBlockNode } from "../documents/DocumentNodes";

/** The block types, in menu order; `label` is the key of the name in `appCopy.canon.editor`. */
export const BLOCKS = [
  { type: "paragraph", label: "paragraph", Icon: Paragraph },
  { type: "h1", label: "heading1", Icon: Heading1 },
  { type: "h2", label: "heading2", Icon: Heading2 },
  { type: "h3", label: "heading3", Icon: Heading3 },
  { type: "bullet", label: "bullet", Icon: ListBullet },
  { type: "number", label: "number", Icon: ListNumber },
  { type: "check", label: "check", Icon: CheckList },
  { type: "quote", label: "quote", Icon: Quote },
  { type: "code", label: "code", Icon: CodeBlock },
] as const;

export type BlockType = (typeof BLOCKS)[number]["type"];

const LIST_COMMANDS = { bullet: INSERT_UNORDERED_LIST_COMMAND, number: INSERT_ORDERED_LIST_COMMAND, check: INSERT_CHECK_LIST_COMMAND };

/** The toolbar works without a caret: it then acts at the end of the text. Call inside an editor update. */
export function $ensureSelection() {
  if (!$getSelection()) $getRoot().selectEnd();
}

/** Turns the block at the selection into `type`; call inside an editor update. */
export function $applyBlock(editor: LexicalEditor, type: BlockType) {
  $ensureSelection();
  const selection = $getSelection();
  if (!$isRangeSelection(selection)) return;
  if (type === "bullet" || type === "number" || type === "check") {
    if (!$isListNode(selection.anchor.getNode().getTopLevelElement())) $setBlocksType(selection, () => $createParagraphNode());
    editor.dispatchCommand(LIST_COMMANDS[type], undefined);
    return;
  }
  $setBlocksType(selection, () => type === "paragraph" ? $createParagraphNode() : type === "quote" ? $createQuoteNode()
    : type === "code" ? new CodeBlockNode() : $createHeadingNode(type));
}

interface Formats { block: BlockType; bold: boolean; link: boolean }
const NO_FORMATS: Formats = { block: "paragraph", bold: false, link: false };

export function useEditorFormats(editor: LexicalEditor | null): Formats {
  const [formats, setFormats] = useState(NO_FORMATS);
  useEffect(() => {
    if (!editor) return;
    const read = () => editor.getEditorState().read(() => {
      const selection = $getSelection();
      if (!$isRangeSelection(selection)) return;
      const anchor = selection.anchor.getNode();
      const top = anchor.getTopLevelElement();
      let block: BlockType = "paragraph";
      if ($isListNode(top)) block = top.getListType();
      else if ($isHeadingNode(top)) block = top.getTag() as BlockType;
      else if ($isQuoteNode(top)) block = "quote";
      else if ($isCodeNode(top)) block = "code";
      setFormats({ block, bold: selection.hasFormat("bold"), link: $isLinkNode(anchor) || $isLinkNode(anchor.getParent()) });
    });
    read();
    return editor.registerUpdateListener(read);
  }, [editor]);
  return editor ? formats : NO_FORMATS;
}
