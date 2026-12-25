import type { Nodes, RootContent } from "mdast";
import { $createParagraphNode, $createTextNode, $getEditor, $getNodeByKey, $getRoot, $insertNodes, $isParagraphNode, type LexicalNode, type RangeSelection } from "lexical";
import { $isListNode, type ListType } from "@lexical/list";
import { BlocksNode, ImageNode, RawMarkdownNode } from "./DocumentNodes";
import { $importBlock, blockMeaning } from "./documentBlocks";
import { $exportBlock } from "./documentBlockExport";
import { $changedMarkdown } from "./documentSettle";
import { parseMarkdown, treeMarkdown } from "./documentTree";
interface Snapshot { raw: string; written: string; modified: boolean; gap: string; next?: string }
export interface MarkdownSource {
  nodes: Map<string, Snapshot>; prefix: string; suffix: string;
  /** The definitions of the source. */ references: string;
  /** What the last export settled. */ settled: Map<string, boolean[]>;
}
function $importPart(raw: string, part: RootContent, source: string): LexicalNode {
  if (part.type === "code" && part.lang === "blocks" && $getEditor().hasNodes([BlocksNode])) {
    try { const spec = JSON.parse(part.value); if (spec.v === 2 && Array.isArray(spec.blocks)) return new BlocksNode(raw); } catch { /* Invalid fences stay verbatim, below. */ }
    // "Save to library" finds a unit by its place among all `blocks` fences.
    return new RawMarkdownNode(raw);
  }
  if (part.type === "paragraph" && part.children.length === 1 && part.children[0]?.type === "image" && part.children[0].url.startsWith("img_") && $getEditor().hasNodes([ImageNode])) return new ImageNode(raw);
  const node = $importBlock(part, source);
  if (!node) return new RawMarkdownNode(raw);
  // Editable only when writing it back means the same to every reader.
  const back = parseMarkdown(nodeMarkdown(node)).children;
  return back.length === 1 && JSON.stringify(blockMeaning(back[0]!)) === JSON.stringify(blockMeaning(part)) ? node : new RawMarkdownNode(raw);
}
interface Unit { node: LexicalNode; start: number; end: number; list: ListType | undefined }
/** Every label the source defines, at any depth, as a short definition: a bare `[label]` would become a link. */
const definitions = (nodes: Nodes[]): string => nodes.map(node => node.type === "definition" ? `[${node.label ?? node.identifier}]: x\n\n`
  : node.type === "footnoteDefinition" ? `[^${node.label ?? node.identifier}]: x\n\n` : "children" in node ? definitions(node.children) : "").join("");
/** The top-level parts of `markdown` as nodes, with their source spans. */
function $importParts(markdown: string): { units: Unit[]; references: string } {
  const parts = parseMarkdown(markdown).children;
  const units: Unit[] = [];
  for (const part of parts) {
    const start = part.position!.start.offset!, end = part.position!.end.offset!;
    const node = $importPart(markdown.slice(start, end), part, markdown);
    const list = $isListNode(node) ? node.getListType() : undefined;
    const last = units.at(-1);
    // Lexical merges neighbouring lists of one type and would drop the second one's source: they stay one verbatim unit.
    if (list && last?.list === list) Object.assign(last, { node: new RawMarkdownNode(markdown.slice(last.start, end)), end });
    else units.push({ node, start, end, list });
  }
  return { units, references: definitions(parts) };
}
/**
 * Inserts Markdown at the selection: one paragraph joins the line, anything else comes in as its blocks.
 * A `pasted` single line stays text where its blocks would split a line or show as source.
 */
export function $insertMarkdown(markdown: string, pasted?: RangeSelection): void {
  const nodes = $importParts(markdown).units.map(unit => unit.node);
  const [only] = nodes;
  if (nodes.length !== 1 || !$isParagraphNode(only)) {
    if (pasted && !/[\r\n]/u.test(markdown.trim()) && (pasted.anchor.getNode().getTopLevelElement()?.getTextContent()
      || nodes.some(node => node instanceof RawMarkdownNode))) pasted.insertText(markdown.replace(/^[\r\n]+|[\r\n]+$/gu, ""));
    else $insertNodes(nodes);
    return;
  }
  // Markdown drops the spaces around a paragraph; in a line they count.
  const lead = /^[ \t]+/u.exec(markdown)?.[0], trail = /[ \t]+$/u.exec(markdown)?.[0];
  $insertNodes([...(lead ? [$createTextNode(lead)] : []), ...only.getChildren(), ...(trail ? [$createTextNode(trail)] : [])]);
}
/** Keep source slices, including inter-node whitespace, until the corresponding node changes. */
export function importDocument(markdown: string): MarkdownSource {
  const root = $getRoot(); root.clear();
  const { units, references } = $importParts(markdown);
  const source: MarkdownSource = { nodes: new Map(), prefix: markdown.slice(0, units[0]?.start ?? markdown.length), suffix: units.length ? markdown.slice(units.at(-1)!.end) : "", references, settled: new Map() };
  units.forEach(({ node, start, end }, index) => source.nodes.set(node.getKey(), {
    raw: markdown.slice(start, end), written: nodeMarkdown(node), modified: false,
    gap: markdown.slice(end, units[index + 1]?.start ?? markdown.length), next: units[index + 1]?.node.getKey(),
  }));
  root.append(...(units.length ? units.map(unit => unit.node) : [$createParagraphNode()]));
  return source;
}
/** A block as the writer alone spells it. Equal writings mean an unchanged block. */
export function nodeMarkdown(node: LexicalNode): string {
  return node instanceof RawMarkdownNode ? node.getTextContent() : treeMarkdown($exportBlock(node));
}
/** Only dirty nodes and their ancestors are visited on editor updates; root order is read on export. */
export function markDocumentChanges(source: MarkdownSource, keys: Iterable<string>) {
  for (const key of keys) {
    const node = $getNodeByKey(key);
    // A removed block keeps its snapshot: undo can bring it back.
    if (!node) continue;
    const top = node.getTopLevelElement();
    const snapshot = top ? source.nodes.get(top.getKey()) : undefined;
    if (snapshot) snapshot.modified = true;
  }
}
/** Undo and redo replace the whole state and name no block, so every block is compared again. */
export function markAllChanged(source: MarkdownSource) { source.nodes.forEach(snapshot => { snapshot.modified = true; }); }
/** An untouched block keeps its exact source, and so does the space between two untouched neighbours. */
export function exportDocument(source: MarkdownSource): string {
  const settled: MarkdownSource["settled"] = new Map();
  const children = $getRoot().getChildren();
  // A pasted block has no snapshot yet: its definitions count from now on.
  for (const node of children) if (node instanceof RawMarkdownNode && !source.nodes.has(node.getKey())) source.references += definitions(parseMarkdown(node.getTextContent()).children);
  const blocks = children.map(node => {
    const prior = source.nodes.get(node.getKey());
    if (prior && !prior.modified) return { ...prior, same: true };
    const written = nodeMarkdown(node), same = prior?.written === written;
    return { raw: same ? prior!.raw : $changedMarkdown(node, source, settled), written, gap: prior?.gap ?? "", next: prior?.next, same };
  });
  // Two unordered lists with one marker would be read as one list: the second takes the other marker.
  const marker = (raw: string) => /^[ \t]*([-*+]) /u.exec(raw)?.[1];
  children.forEach((node, index) => {
    const before = index ? marker(blocks[index - 1]!.raw) : undefined;
    if (!before || !$isListNode(node) || node.getListType() === "number" || marker(blocks[index]!.raw) !== before) return;
    blocks[index] = { ...blocks[index]!, raw: $changedMarkdown(node, source, settled, before === "-" ? "*" : "-"), same: false };
  });
  source.settled = settled;
  // A block written anew starts at column 0, so the indent its source had before it goes.
  const unindented = (before: string) => before.replace(/[ \t]+$/u, "");
  if (blocks[0] && !blocks[0].same) source.prefix = unindented(source.prefix);
  return source.prefix + blocks.map((block, index) => {
    const next = children[index + 1]?.getKey();
    const kept = /\n[ \t]*\r?\n/u.test(block.gap) || (block.same && blocks[index + 1]?.same && block.next === next);
    const spaced = next ? (kept ? block.gap : "\n\n") : "";
    const gap = blocks[index + 1]?.same === false ? unindented(spaced) : spaced;
    source.nodes.set(children[index]!.getKey(), { raw: block.raw, written: block.written, modified: false, gap, next });
    return block.raw + gap;
  }).join("") + source.suffix;
}
