import type { BlockContent, List, ListItem, PhrasingContent } from "mdast";
import { $isElementNode, $isLineBreakNode, $isTextNode, type ElementNode, type LexicalNode } from "lexical";
import { $isHeadingNode, $isQuoteNode } from "@lexical/rich-text";
import { $isListItemNode, $isListNode, type ListNode } from "@lexical/list";
import { $isLinkNode } from "@lexical/link";
import { $isCodeNode } from "@lexical/code-core";
import { InlineImageNode } from "./DocumentNodes";
import { FORMATS, WRAPPERS, type Wrapper } from "./documentBlocks";
import { URL_TEXT } from "./documentTree";

export function $exportBlock(node: LexicalNode): BlockContent {
  if ($isListNode(node)) return $exportList(node);
  if ($isCodeNode(node)) return { type: "code", lang: node.getLanguage() ?? null, value: node.getTextContent() };
  const children = $isElementNode(node) ? $exportInline(node) : [];
  if ($isHeadingNode(node)) return { type: "heading", depth: Number(node.getTag()[1]) as 1, children };
  if ($isQuoteNode(node)) return { type: "blockquote", children: [{ type: "paragraph", children }] };
  return { type: "paragraph", children };
}

function $exportList(list: ListNode): List {
  const items: ListItem[] = [];
  for (const item of list.getChildren()) {
    if (!$isListItemNode(item)) continue;
    const nested = item.getFirstChild();
    // Lexical keeps a nested list in an item of its own, after the item it belongs to.
    if ($isListNode(nested)) {
      if (!items.length) items.push({ type: "listItem", spread: false, children: [] });
      items.at(-1)!.children.push($exportList(nested));
    } else items.push({ type: "listItem", spread: false, checked: list.getListType() === "check" ? item.getChecked() ?? false : null, children: [{ type: "paragraph", children: $exportInline(item) }] });
  }
  // Markdown cannot write an empty checklist item.
  const writable = list.getListType() === "check" ? items.filter(item => !item.children.every(child =>
    child.type === "paragraph" && child.children.every(part => part.type === "text" && !part.value.trim()))) : items;
  return { type: "list", ordered: list.getListType() === "number", start: list.getListType() === "number" ? list.getStart() : null, spread: false, children: writable };
}

interface Run { formats: Wrapper[]; text?: string; code?: boolean; node?: PhrasingContent }

function $exportInline(parent: ElementNode): PhrasingContent[] {
  const runs: Run[] = [];
  for (const node of parent.getChildren()) {
    if ($isTextNode(node)) {
      const formats = WRAPPERS.filter(wrapper => node.hasFormat(FORMATS[wrapper])), code = node.hasFormat("code"), last = runs.at(-1);
      if (last?.text !== undefined && last.code === code && last.formats.join() === formats.join()) last.text += node.getTextContent();
      else runs.push({ formats, code, text: node.getTextContent() });
    } else if ($isLineBreakNode(node)) runs.push({ formats: [], node: { type: "break" } });
    else if ($isLinkNode(node)) runs.push({ formats: [], node: { type: "link", url: node.getURL(), title: node.getTitle(), children: $exportInline(node) as never } });
    else if (node instanceof InlineImageNode) runs.push({ formats: [], node: { type: "image", url: node.__url, alt: node.__alt, title: node.__title } });
  }
  return nest(settleEdges(runs));
}

const plain = (run: Run | undefined) => run?.text !== undefined && !run.code ? run.text : undefined;
const WORD = /[^\s\p{P}\p{S}]/u;
/** A bare address at the end, with the spaces and punctuation before it. */
const END_ADDRESS = new RegExp(`[\\s\\p{P}\\p{S}]*${URL_TEXT.source}$`, "u");

/**
 * CommonMark closes `**` only next to a letter or outside punctuation: `**초안(저장)**은` is not bold.
 * Spaces at the edge of a format, and punctuation there that touches a word outside, leave the format.
 * So does a bare address before a word: there it would swallow the closing marks and the word.
 */
function settleEdges(runs: Run[]): Run[] {
  const out: Run[] = [];
  runs.forEach((run, index) => {
    const text = plain(run);
    if (text === undefined || !run.formats.length) { out.push(run); return; }
    const edge = (other: Run | undefined, touching: string) => {
      const shared = run.formats.filter(format => other?.formats.includes(format));
      return { shared, open: shared.length < run.formats.length, word: WORD.test(touching) };
    };
    const before = edge(runs[index - 1], plain(runs[index - 1])?.at(-1) ?? ""), after = edge(runs[index + 1], plain(runs[index + 1])?.[0] ?? "");
    const head = before.open ? (before.word ? /^[\s\p{P}\p{S}]*/u : /^\s*/u).exec(text)![0] : "";
    const rest = text.slice(head.length);
    const tail = after.open ? ((after.word && END_ADDRESS.exec(rest)) || (after.word ? /[\s\p{P}\p{S}]*$/u : /\s*$/u).exec(rest)!)[0] : "";
    const inner = rest.slice(0, rest.length - tail.length);
    if (head) out.push({ formats: before.shared, text: head });
    if (inner) out.push({ ...run, text: inner });
    if (tail) out.push({ formats: after.shared, text: tail });
  });
  return out;
}

/** The format that covers the longest stretch goes outside, so overlapping formats nest. */
function nest(runs: Run[], used: Wrapper[] = []): PhrasingContent[] {
  const out: PhrasingContent[] = [];
  for (let index = 0; index < runs.length;) {
    const run = runs[index]!;
    const lengths = run.formats.filter(format => !used.includes(format)).map(format => {
      let end = index;
      while (runs[end]?.formats.includes(format)) end++;
      return { format, end };
    }).sort((a, b) => b.end - a.end);
    const outer = lengths[0];
    if (outer) out.push({ type: outer.format, children: nest(runs.slice(index, outer.end), [...used, outer.format]) as never });
    else out.push(run.node ?? { type: run.code ? "inlineCode" : "text", value: run.text ?? "" });
    index = outer?.end ?? index + 1;
  }
  return out;
}
