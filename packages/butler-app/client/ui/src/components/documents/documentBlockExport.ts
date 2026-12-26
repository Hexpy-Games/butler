import type { BlockContent, List, ListItem, PhrasingContent } from "mdast";
import { $getState, $isElementNode, $isLineBreakNode, $isParagraphNode, $isTextNode, type ElementNode, type LexicalNode } from "lexical";
import { $isHeadingNode, $isQuoteNode } from "@lexical/rich-text";
import { $isListItemNode, $isListNode, type ListNode } from "@lexical/list";
import { $isLinkNode } from "@lexical/link";
import { $isCodeNode } from "@lexical/code-core";
import { InlineImageNode } from "./DocumentNodes";
import { $spelledIn, FORMATS, MARKER, SPELLING, SPREAD, WRAPPERS, linkTarget, type Wrapper } from "./documentBlocks";
import { splitKept, type Spelling } from "./documentTree";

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
    } else items.push({ type: "listItem", spread: $getState(item, SPREAD), checked: list.getListType() === "check" ? item.getChecked() ?? false : null, children: [{ type: "paragraph", children: $exportInline(item) }] });
  }
  // Markdown cannot write an empty checklist item.
  const writable = list.getListType() === "check" ? items.filter(item => !item.children.every(child =>
    child.type === "paragraph" && child.children.every(part => part.type === "text" && !part.value.trim()))) : items;
  const marker = $getState(list, MARKER), fits = (list.getListType() === "number" ? /^[.)]$/u : /^[-*+]$/u).test(marker);
  return { type: "list", ordered: list.getListType() === "number", start: list.getListType() === "number" ? list.getStart() : null,
    spread: $getState(list, SPREAD), data: { marker: fits ? marker : undefined }, children: writable };
}

interface Run { formats: Wrapper[]; text?: string; code?: boolean; node?: PhrasingContent; spelled?: Spelling[] }

/** The opening of a formula that Markdown reads as a block when its lines hold nothing else. */
const DISPLAY = /^(?:\$\$|\\\[)/u;

/** The offsets of the display formulas at the end of a block that have their lines to themselves. */
function ownLines(parts: string[]): Set<number> {
  const offsets = new Set<number>();
  let at = parts.join("").length;
  for (let index = parts.length - 2; index > 0; index -= 2) {
    const formula = parts[index]!, after = parts[index + 1]!;
    if (!DISPLAY.test(formula) || after.trim() || (index < parts.length - 2 && !after.includes("\n"))) break;
    at -= formula.length + after.length;
    offsets.add(at);
  }
  return offsets;
}

function $exportInline(parent: ElementNode): PhrasingContent[] {
  const runs: Run[] = [];
  const parts = splitKept(parent.getTextContent());
  const kept = parts.flatMap((part, index) => Array<boolean>(part.length).fill(index % 2 === 1));
  // Only an unformatted display formula that is a whole paragraph keeps its lines: elsewhere the next line could start a list or a heading.
  const alone = parts.length === 3 && !parts[0] && !parts[2] && DISPLAY.test(parts[1]!) && $isParagraphNode(parent)
    && parent.getChildren().every(child => $isLineBreakNode(child) || ($isTextNode(child) && !child.getFormat()));
  const lines = $isHeadingNode(parent) || $isLinkNode(parent) ? new Set<number>() : ownLines(parts);
  let at = 0;
  for (const node of parent.getChildren()) {
    if ($isTextNode(node)) {
      const formats = WRAPPERS.filter(wrapper => node.hasFormat(FORMATS[wrapper])), code = node.hasFormat("code"), last = runs.at(-1);
      if (last?.text !== undefined && last.code === code && last.formats.join() === formats.join()) {
        if (!code) (last.spelled ??= []).push(...$spelledIn(node, last.text.length));
        last.text += node.getTextContent();
      } else runs.push({ formats, code, text: node.getTextContent(), spelled: code ? undefined : $spelledIn(node, 0) });
    } else if ($isLineBreakNode(node)) {
      const last = runs.at(-1), next = node.getNextSibling();
      // A line break inside a formula belongs to it.
      if (kept[at] && last?.text !== undefined && !last.code) last.text += alone ? "\n" : " ";
      else if (lines.has(at + 1) && $isTextNode(next) && !next.getFormat()) {
        // A display formula at the end of the block has a line of its own; a hard break before it would show as a backslash.
        while (runs.at(-1)?.node?.type === "break") runs.pop();
        if (runs.some(run => run.text === undefined || run.text.trim())) runs.push({ formats: [], text: "\n" });
      } else runs.push({ formats: [], node: { type: "break", data: { source: $getState(node, SPELLING)?.source } } });
    } else if ($isLinkNode(node)) {
      const spelling = $getState(node, SPELLING);
      const source = spelling?.text === linkTarget(node.getURL(), node.getTitle()) && (!spelling.source.startsWith("<")
        || (spelling.source === "<" + node.getTextContent() + ">" && node.getChildren().every(child => $isTextNode(child) && !child.getFormat())))
        ? spelling.source : undefined;
      runs.push({ formats: [], node: { type: "link", url: node.getURL(), title: node.getTitle(), data: { source }, children: $exportInline(node) as never } });
    } else if (node instanceof InlineImageNode) runs.push({ formats: [], node: { type: "image", url: node.__url, alt: node.__alt, title: node.__title } });
    at += node.getTextContentSize();
  }
  // A line break with nothing after it would show as a backslash.
  // In a link, text may still follow.
  const blank = (run?: Run) => run?.text !== undefined && !run.code && /^[ \t]*$/u.test(run.text);
  while (!$isLinkNode(parent) && (runs.at(-1)?.node?.type === "break" || (blank(runs.at(-1)) && runs.at(-2)?.node?.type === "break"))) runs.pop();
  return nest(settleEdges(runs));
}

const plain = (run: Run | undefined) => run?.text !== undefined && !run.code ? run.text : undefined;
const WORD = /[^\s\p{P}\p{S}]/u;
const EDGE = "[\\s\\p{P}\\p{S}]*";
const HEAD = new RegExp(`^${EDGE}`, "u"), TAIL = new RegExp(`${EDGE}$`, "u");
/** How much of an edge that touches a word leaves the format: punctuation and spaces, and a formula or address there as a whole. */
function leaving(text: string, atEnd: boolean): number {
  const parts = splitKept(text);
  if (atEnd) parts.reverse();
  const loose = (part = "") => (atEnd ? TAIL : HEAD).exec(part)![0].length;
  // An address starts with a letter, so at the start it can stay.
  if (parts[0] || !parts[1] || (!atEnd && WORD.test(parts[1][0]!))) return loose(parts[0]);
  return parts[1].length + loose(parts[2]);
}

const cut = (run: Run, from: number, to: number, formats: Wrapper[]): Run => ({ ...run, formats, text: run.text!.slice(from, to),
  spelled: run.spelled?.filter(item => item.at >= from && item.at + item.text.length <= to).map(item => ({ ...item, at: item.at - from })) });

/**
 * CommonMark closes `**` only next to a letter or outside punctuation: `**초안(저장)**은` is not bold.
 * Spaces at the edge of a format, and punctuation there that touches a word outside, leave the format.
 * So does a formula, and a bare address before a word, each as a whole: marks inside a formula are not read,
 * and an address would swallow the closing marks and the word.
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
    const head = text.slice(0, before.open ? (before.word ? leaving(text, false) : /^\s*/u.exec(text)![0].length) : 0);
    const rest = text.slice(head.length);
    const length = after.open ? (after.word ? leaving(rest, true) : /\s*$/u.exec(rest)![0].length) : 0;
    const inner = rest.slice(0, rest.length - length), tail = rest.slice(rest.length - length);
    if (head) out.push(cut(run, 0, head.length, before.shared));
    if (inner) out.push(cut(run, head.length, head.length + inner.length, run.formats));
    if (tail) out.push(cut(run, text.length - tail.length, text.length, after.shared));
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
    else out.push(run.node ?? (run.code ? { type: "inlineCode", value: run.text ?? "" } : { type: "text", value: run.text ?? "", data: { spelled: run.spelled } }));
    index = outer?.end ?? index + 1;
  }
  return out;
}
