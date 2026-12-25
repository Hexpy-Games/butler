import type { BlockContent, Nodes } from "mdast";
import type { LexicalNode } from "lexical";
import { RawMarkdownNode } from "./DocumentNodes";
import { blockMeaning } from "./documentBlocks";
import { $exportBlock } from "./documentBlockExport";
import type { MarkdownSource } from "./documentMarkdown";
import { closesFormula, parseMarkdown, treeMarkdown } from "./documentTree";

/** Characters one export reads at most to search which of the characters that need their escape do not; the rest keep the writer's. */
export const READ_LIMIT = 20_000;
/** One export: what it settled, and how much it may still read in search. */
export interface Settling { settled: MarkdownSource["settled"]; left: number }
/** What a reader makes of `markdown`, as one string. */
export const reading = (markdown: string): string => JSON.stringify(parseMarkdown(markdown).children.map(blockMeaning));
interface Choice { kept: boolean; spelled: boolean; bracket: boolean }
type Choices = Map<Nodes, Map<number, Choice>>;
const choicesIn = (node: Nodes, offered: Choices): Choice[] => [
  ...(offered.get(node)?.values() ?? []), ...("children" in node ? node.children.flatMap(child => choicesIn(child, offered)) : []),
];

/** The blocks whose text is read on its own: each list item without its nested lists, or the block itself. */
const leaves = (block: BlockContent): BlockContent[] => block.type !== "list" ? [block] : block.children.flatMap(item => [
  { ...block, children: [{ ...item, children: item.children.filter(child => child.type !== "list") }] },
  ...item.children.flatMap(child => child.type === "list" ? leaves(child) : []),
]);

/**
 * Decides for each part of `leaf` that the source spells in its own way, and for each bare character the writer would escape:
 * it stays as in the source as long as the text reads the same.
 */
function settle(leaf: BlockContent, choices: Choice[], write: (part: BlockContent) => string, source: MarkdownSource, pass: Settling): void {
  if (!choices.length) return;
  const references = choices.some(choice => choice.bracket) ? source.references : "";
  const key = JSON.stringify([leaf, references]), known = source.settled.get(key);
  if (known) choices.forEach((choice, index) => { choice.kept = known[index]!; });
  else {
    const read = (markdown: string) => reading(`${markdown}\n\n${references}`);
    const plain = write(leaf), meaning = read(plain), leafLength = plain.length + references.length;
    const holds = (group: Choice[]) => {
      group.forEach(choice => { choice.kept = true; });
      if (read(write(leaf)) === meaning) return true;
      group.forEach(choice => { choice.kept = false; });
      return false;
    };
    const search = (group: Choice[]) => {
      if (group.length < 2) return;
      for (const half of [group.slice(0, group.length >> 1), group.slice(group.length >> 1)]) {
        if (pass.left <= 0) return;
        pass.left -= leafLength;
        if (!holds(half)) search(half);
      }
    };
    // What the source spells comes first, and mostly holds as a whole.
    if (!holds(choices)) for (const group of [choices.filter(choice => choice.spelled), choices.filter(choice => !choice.spelled)]) if (!holds(group)) search(group);
  }
  pass.settled.set(key, choices.map(choice => choice.kept));
}

/** A changed block as the writer alone spells it (`written`), and with every part the edit left alone spelled as in its source (`raw`). */
export function $changedMarkdown(node: LexicalNode, source: MarkdownSource, pass: Settling, priors: { raw: string; written: string }[] = [], marker?: string): { raw: string; written: string } {
  if (node instanceof RawMarkdownNode) { const written = node.getTextContent(); return { raw: written, written }; }
  const block = $exportBlock(node), offered: Choices = new Map();
  if (marker && block.type === "list") block.data = { marker };
  const writeAs = (part: BlockContent, decided?: boolean) => treeMarkdown(part, (node, at, spelled) => {
    const choices = offered.get(node) ?? new Map<number, Choice>();
    offered.set(node, choices);
    let choice = choices.get(at);
    if (!choice) { choice = { kept: false, spelled, bracket: node.type === "text" && node.value[at] === "[" }; choices.set(at, choice); }
    return choice.kept;
  }, decided);
  const written = writeAs(block);
  // The first writing of the whole block decides for each of its parts.
  const references = closesFormula(written), write = (part: BlockContent) => writeAs(part, references);
  const same = priors.find(prior => prior.written === written);
  if (same) return { raw: same.raw, written };
  if (offered.size) leaves(block).forEach(leaf => settle(leaf, choicesIn(leaf, offered), write, source, pass));
  return { raw: offered.size ? write(block) : written, written };
}
