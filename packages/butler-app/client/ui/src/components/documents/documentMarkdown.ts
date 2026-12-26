import type { RootContent } from "mdast";
import { $createParagraphNode, $createTextNode, $getEditor, $getNodeByKey, $getRoot, $insertNodes, $isParagraphNode, type LexicalNode, type RangeSelection } from "lexical";
import { $isListNode, type ListType } from "@lexical/list";
import { BlocksNode, ImageNode, RawMarkdownNode } from "./DocumentNodes";
import { $importBlock, blockMeaning } from "./documentBlocks";
import { $exportBlock } from "./documentBlockExport";
import { $changedMarkdown, READ_LIMIT, reading, type Settling } from "./documentSettle";
import { parseMarkdown, treeMarkdown } from "./documentTree";
interface Snapshot {
  raw: string; written: string; modified: boolean; gap: string; next?: string;
  /** As it was read. */ first?: { raw: string; written: string };
}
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
/** Every label the source defines, as a short definition: a bare `[label]` would become a link. */
const definitions = (parts: RootContent[]): string => parts.map(part => part.type === "definition" ? `[${part.label ?? part.identifier}]: x\n\n`
  : part.type === "footnoteDefinition" ? `[^${part.label ?? part.identifier}]: x\n\n` : "").join("");
/** The top-level parts of `markdown` as nodes, with their source spans. */
function $importParts(markdown: string): { units: Unit[]; references: string } {
  const parts = parseMarkdown(markdown).children;
  const units: Unit[] = [];
  for (const part of parts) {
    const from = part.position!.start.offset!, end = part.position!.end.offset!, last = units.at(-1);
    // The indent of the first line belongs to the block, as that of its other lines does.
    const floor = last?.end ?? 0, indented = from - /[ \t]*$/u.exec(markdown.slice(floor, from))![0].length;
    const start = indented === floor || /[\r\n]/u.test(markdown[indented - 1]!) ? indented : from;
    const node = $importPart(markdown.slice(start, end), part, markdown);
    const list = $isListNode(node) ? node.getListType() : undefined;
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
/** Keep source slices, including inter-node whitespace, until the corresponding node changes. Undo can bring back the blocks of the `previous` text. */
export function importDocument(markdown: string, previous?: MarkdownSource): MarkdownSource {
  const root = $getRoot(); root.clear();
  const { units, references } = $importParts(markdown);
  const source: MarkdownSource = { nodes: new Map(previous?.nodes), prefix: markdown.slice(0, units[0]?.start ?? markdown.length), suffix: units.length ? markdown.slice(units.at(-1)!.end) : "", references, settled: new Map() };
  units.forEach(({ node, start, end }, index) => {
    const first = { raw: markdown.slice(start, end), written: nodeMarkdown(node) };
    source.nodes.set(node.getKey(), { ...first, first, modified: false, gap: markdown.slice(end, units[index + 1]?.start ?? markdown.length), next: units[index + 1]?.node.getKey() });
  });
  root.append(...(units.length ? units.map(unit => unit.node) : [$createParagraphNode()]));
  return source;
}
/** A block as the writer alone spells it. Equal writings mean an unchanged block. */
export function nodeMarkdown(node: LexicalNode): string {
  return node instanceof RawMarkdownNode ? node.getTextContent() : treeMarkdown($exportBlock(node));
}
/** Whether the document writes nothing; stops at the first block that does. */
export const $isBlankDocument = (): boolean => $getRoot().getChildren().every(node => !nodeMarkdown(node).trim());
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
  const pass: Settling = { settled: new Map(), left: READ_LIMIT };
  const children = $getRoot().getChildren();
  const blocks = children.map(node => {
    const prior = source.nodes.get(node.getKey());
    if (prior && !prior.modified) return { ...prior, same: true };
    const { raw, written } = $changedMarkdown(node, source, pass, prior ? [...(prior.first ? [prior.first] : []), prior] : []);
    return { raw, written, first: prior?.first, gap: prior?.gap ?? "", next: prior?.next, same: prior?.raw === raw && prior.written === written };
  });
  // Two unordered lists with one marker would be read as one list: the second takes the other marker.
  // An indented block under a list would be read as part of that list, unless it is unchanged and was already below it: it is written anew, without its indent.
  const marker = (raw: string) => /^[ \t]*([-*+]) /u.exec(raw)?.[1];
  children.forEach((node, index) => {
    const above = blocks[index - 1], before = above && marker(above.raw);
    const merges = before !== undefined && $isListNode(node) && node.getListType() !== "number" && marker(blocks[index]!.raw) === before;
    const joins = above !== undefined && /^[ \t]*(?:[-*+]|\d+[.)])[ \t]/u.test(above.raw) && (above.next !== node.getKey() || !blocks[index]!.same)
      && /^[ \t]/u.test(blocks[index]!.raw);
    if (!merges && !joins) return;
    const other = before === "-" ? "*" : "-";
    blocks[index] = { ...blocks[index]!, raw: $changedMarkdown(node, source, pass, undefined, merges ? other : undefined).raw, same: false };
  });
  source.settled = pass.settled;
  return source.prefix + blocks.map((block, index) => {
    const next = children[index + 1]?.getKey();
    const after = blocks[index + 1];
    // Blocks may follow each other without a blank line: that stays as long as they read the same. Its first lines decide that.
    const below = after?.raw.split("\n", 3).join("\n");
    const kept = /\n[ \t]*\r?\n/u.test(block.gap) || (after !== undefined && block.next === next
      && ((block.same && after.same) || reading(block.raw + block.gap + below) === reading(`${block.raw}\n\n${below}`)));
    const gap = next ? (kept ? block.gap : "\n\n") : "";
    source.nodes.set(children[index]!.getKey(), { raw: block.raw, written: block.written, first: block.first, modified: false, gap, next });
    return block.raw + gap;
  }).join("") + source.suffix;
}
