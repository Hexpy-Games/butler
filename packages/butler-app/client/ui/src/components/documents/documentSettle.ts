import type { BlockContent, Nodes } from "mdast";
import type { LexicalNode } from "lexical";
import { RawMarkdownNode } from "./DocumentNodes";
import { blockMeaning } from "./documentBlocks";
import { $exportBlock } from "./documentBlockExport";
import type { MarkdownSource } from "./documentMarkdown";
import { parseMarkdown, treeMarkdown } from "./documentTree";

/** Characters read at most to settle one text; text full of characters that need their escape keeps the writer's for the rest. */
const READ_LIMIT = 200_000;
interface Choice { kept: boolean; spelled: boolean; bracket: boolean }
type Choices = Map<Nodes, Map<number, Choice>>;

/** The blocks whose text is read on its own: each list item without its nested lists, or the block itself. */
const leaves = (block: BlockContent): BlockContent[] => block.type !== "list" ? [block] : block.children.flatMap(item => [
  { ...block, children: [{ ...item, children: item.children.filter(child => child.type !== "list") }] },
  ...item.children.flatMap(child => child.type === "list" ? leaves(child) : []),
]);

/**
 * Decides for each part of `leaf` that the source spells in its own way, and for each bare character the writer would escape:
 * it stays as in the source as long as the text reads the same.
 */
function settle(leaf: BlockContent, offered: Choices, source: MarkdownSource, settled: MarkdownSource["settled"]): void {
  const all: Choice[] = [];
  const write = () => treeMarkdown(leaf, (node, at, spelled) => {
    const choices = offered.get(node) ?? new Map<number, Choice>();
    offered.set(node, choices);
    let choice = choices.get(at);
    if (!choice) { choice = { kept: false, spelled, bracket: node.type === "text" && node.value[at] === "[" }; choices.set(at, choice); all.push(choice); }
    return choice.kept;
  });
  const plain = write(), choices = [...all];
  if (!choices.length) return;
  const references = choices.some(choice => choice.bracket) ? source.references : "";
  const key = JSON.stringify([leaf, references]), known = source.settled.get(key);
  if (known) choices.forEach((choice, index) => { choice.kept = known[index]!; });
  else {
    let left = READ_LIMIT;
    const read = (markdown: string) => {
      left -= markdown.length + references.length;
      return JSON.stringify(parseMarkdown(`${markdown}\n\n${references}`).children.map(blockMeaning));
    };
    const meaning = read(plain);
    const keep = (group: Choice[]) => {
      if (!group.length || left <= 0) return;
      group.forEach(choice => { choice.kept = true; });
      if (read(write()) === meaning) return;
      group.forEach(choice => { choice.kept = false; });
      if (group.length > 1) { keep(group.slice(0, group.length >> 1)); keep(group.slice(group.length >> 1)); }
    };
    keep(choices.filter(choice => choice.spelled));
    keep(choices.filter(choice => !choice.spelled));
  }
  settled.set(key, choices.map(choice => choice.kept));
}

/** A changed block, with every part the edit left alone spelled as in its source. */
export function $changedMarkdown(node: LexicalNode, source: MarkdownSource, settled: MarkdownSource["settled"], marker?: string): string {
  if (node instanceof RawMarkdownNode) return node.getTextContent();
  const block = $exportBlock(node), offered: Choices = new Map();
  if (marker && block.type === "list") block.data = { marker };
  leaves(block).forEach(leaf => settle(leaf, offered, source, settled));
  return treeMarkdown(block, (part, at) => offered.get(part)?.get(at)?.kept ?? false);
}
