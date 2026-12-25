import type { BlockContent, DefinitionContent, List, PhrasingContent, RootContent } from "mdast";
import { $createLineBreakNode, $createParagraphNode, $createTextNode, $getEditor, type ElementNode, type LexicalNode, type TextFormatType } from "lexical";
import { $createHeadingNode, $createQuoteNode, type HeadingTagType } from "@lexical/rich-text";
import { $createListItemNode, $createListNode, type ListNode } from "@lexical/list";
import { $createLinkNode } from "@lexical/link";
import { CodeBlockNode, InlineImageNode } from "./DocumentNodes";

type Block = RootContent | BlockContent | DefinitionContent;
export const FORMATS = { strong: "bold", emphasis: "italic", delete: "strikethrough" } as const;
export type Wrapper = keyof typeof FORMATS;
export const WRAPPERS = Object.keys(FORMATS) as Wrapper[];

/** The editable node for a parsed block, or null for syntax the editor has no node for. */
export function $importBlock(block: Block, source: string): ElementNode | null {
  if (block.type === "paragraph" || block.type === "heading") {
    const inline = $importInline(block.children, source);
    return inline && (block.type === "heading" ? $createHeadingNode(`h${block.depth}` as HeadingTagType) : $createParagraphNode()).append(...inline);
  }
  if (block.type === "blockquote") {
    const only = block.children.length === 1 ? block.children[0]! : null;
    const inline = only?.type === "paragraph" ? $importInline(only.children, source) : null;
    return inline && $createQuoteNode().append(...inline);
  }
  if (block.type === "code" && !block.meta) {
    const lines = block.value.split("\n").map(line => line ? [$createTextNode(line)] : []);
    return new CodeBlockNode(block.lang ?? undefined).append(...lines.flatMap((line, index) => index ? [$createLineBreakNode(), ...line] : line));
  }
  return block.type === "list" ? $importList(block, source) : null;
}

function $importList(list: List, source: string): ListNode | null {
  const checks = list.children.filter(item => typeof item.checked === "boolean").length;
  if (checks && (list.ordered || checks < list.children.length)) return null;
  const node = $createListNode(checks ? "check" : list.ordered ? "number" : "bullet", list.start ?? 1);
  for (const item of list.children) {
    const [first, ...rest] = item.children;
    if (first && first.type !== "paragraph") return null;
    const inline = $importInline(first?.children ?? [], source);
    if (!inline) return null;
    node.append($createListItemNode(item.checked ?? undefined).append(...inline));
    for (const child of rest) {
      const nested = child.type === "list" ? $importList(child, source) : null;
      if (!nested) return null;
      node.append($createListItemNode().append(nested));
    }
  }
  return node;
}

function $importInline(parts: PhrasingContent[], source: string, formats: TextFormatType[] = []): LexicalNode[] | null {
  const nodes: LexicalNode[] = [];
  for (const part of parts) {
    if (part.type === "text" || part.type === "inlineCode" || part.type === "math") {
      const text = $createTextNode(part.value);
      new Set(part.type === "inlineCode" ? [...formats, "code" as const] : formats).forEach(format => text.toggleFormat(format));
      nodes.push(text);
    } else if (part.type === "break") nodes.push($createLineBreakNode());
    else if (part.type === "strong" || part.type === "emphasis" || part.type === "delete") {
      const inner = $importInline(part.children, source, [...formats, FORMATS[part.type]]);
      if (!inner) return null;
      nodes.push(...inner);
    } else if (part.type === "link") {
      const inner = $importInline(part.children, source, formats);
      if (!inner) return null;
      // A bare address is text that readers link by themselves; the parser may give it no position.
      const start = part.position?.start.offset;
      if (start !== undefined && /[[<]/u.test(source[start]!)) nodes.push($createLinkNode(part.url, { title: part.title }).append(...inner));
      else nodes.push(...inner);
    } else if (part.type === "image" && /^attachment:/iu.test(part.url) && $getEditor().hasNodes([InlineImageNode])) {
      nodes.push(new InlineImageNode(part.url, part.alt ?? "", part.title ?? null));
    } else return null;
  }
  return nodes;
}

/** What a reader gets from a block; blank lines between list items and the order of nested formats do not count. */
export function blockMeaning(block: Block): unknown {
  if (block.type === "paragraph" || block.type === "heading") return [block.type, block.type === "heading" ? block.depth : 0, inlineMeaning(block.children)];
  if (block.type === "blockquote") return [block.type, block.children.map(blockMeaning)];
  if (block.type === "code") return [block.type, block.lang ?? null, block.meta ?? null, block.value];
  if (block.type === "list") return [block.type, block.ordered, block.start, block.children.map(item => [item.checked ?? null, item.children.map(blockMeaning)])];
  return [block.type];
}
function inlineMeaning(parts: PhrasingContent[], formats: string[] = [], out: unknown[][] = []): unknown[][] {
  for (const part of parts) {
    if (part.type === "text" || part.type === "inlineCode") {
      const kind = [part.type, [...new Set(formats)].sort().join()].join(" "), last = out.at(-1);
      if (last?.[0] === kind) last[1] = String(last[1]) + part.value; else out.push([kind, part.value]);
    } else if (part.type === "link") out.push([part.type, part.url, part.title ?? null, inlineMeaning(part.children, formats)]);
    else if (part.type === "image") out.push([part.type, part.url, part.alt ?? "", part.title ?? null]);
    else if (part.type === "math") out.push([part.type, part.value]);
    else if ("children" in part) inlineMeaning(part.children as PhrasingContent[], [...formats, part.type], out);
    else out.push([part.type]);
  }
  return out;
}
