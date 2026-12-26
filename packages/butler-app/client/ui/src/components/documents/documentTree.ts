import type { Break, Link, List, Literal, Nodes, Root, RootContent, Text } from "mdast";
import { fromMarkdown, type Extension, type Handle as ReadHandle } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfmStrikethroughToMarkdown } from "mdast-util-gfm-strikethrough";
import { gfmTaskListItemToMarkdown } from "mdast-util-gfm-task-list-item";
import { defaultHandlers, toMarkdown, type Handle } from "mdast-util-to-markdown";
import { gfm } from "micromark-extension-gfm";
import { matchMath } from "../../../../../../butler-protocol/src/math-delimiters";
import { mathSyntax } from "../markdown/remarkMath";

/** How a source spells the text at `at`: `\(` for "(", `&amp;` for "&". */
export interface Spelling { at: number; text: string; source: string }
declare module "mdast" {
  /** A formula; `value` is its source with the delimiters. */
  interface Formula extends Literal { type: "math" }
  interface PhrasingContentMap { math: Formula }
  interface RootContentMap { math: Formula }
  interface TextData { spelled?: Spelling[] }
  /** `source` is written in place of the writer's own form. */
  interface BreakData { source?: string }
  interface LinkData { source?: string }
  /** The bullet, or the delimiter after a number. */
  interface ListData { marker?: string }
}

type Spelled = { type: "spelled"; value: string; source: string; position: Text["position"] };
/**
 * Reads escapes and character references as nodes of their own, then joins them with the text around them, which notes how its source spells them.
 * A text that GFM splits afterwards for an address loses the note, and is then written the writer's way.
 */
function spelledText(): Extension {
  const enter: ReadHandle = function (token) {
    const node = { type: "spelled", value: "", source: this.sliceSerialize(token), position: { start: token.start, end: token.end } };
    (this.stack.at(-1) as Root).children.push(node as never);
    this.stack.push(node as never);
  };
  const join = (node: Nodes): void => {
    if (!("children" in node)) return;
    const joined: Nodes[] = [];
    for (const child of node.children as (Nodes | Spelled)[]) {
      if (child.type !== "text" && child.type !== "spelled") { joined.push(child); join(child); continue; }
      let last = joined.at(-1);
      if (last?.type !== "text") { last = { type: "text", value: "", position: child.position }; joined.push(last); }
      if (child.type === "spelled") ((last.data ??= {}).spelled ??= []).push({ at: last.value.length, text: child.value, source: child.source });
      last.value += child.value;
      last.position = { start: last.position!.start, end: child.position!.end };
    }
    node.children = joined as never;
  };
  return { enter: { characterEscape: enter, characterReference: enter }, transforms: [join] };
}

/** The one Markdown grammar the readers use (remark-gfm and formulas). */
export const parseMarkdown = (markdown: string): Root => {
  const math = mathSyntax(() => markdown);
  return fromMarkdown(markdown, { extensions: [gfm(), ...math.extensions], mdastExtensions: [spelledText(), gfmFromMarkdown(), ...math.mdastExtensions] });
};

const URL_TEXT = /(https?:\/\/[^\s<]+|www\.[^\s<]+)/gu;
const ADDRESS = new RegExp(URL_TEXT.source, "uy");
const ADDRESS_END = new RegExp(`${URL_TEXT.source}$`, "u");
/** Text at even places, and between it the addresses and formulas that stay as typed. */
export function splitKept(value: string): string[] {
  const parts = [""];
  for (let at = 0; at < value.length;) {
    ADDRESS.lastIndex = at;
    const end = ADDRESS.test(value) ? ADDRESS.lastIndex : matchMath(value, at)?.end;
    if (end) { parts.push(value.slice(at, end), ""); at = end; }
    else parts[parts.length - 1] += value[at++];
  }
  return parts;
}
/** Decides whether a character of a text node, or another node (at 0), is written as its source has it (`spelled`: by more than the bare character), not as the writer would. */
export type Keep = (node: Nodes, at: number, spelled: boolean) => boolean;
const PUNCTUATION = /[!-/:-@[-`{-~]/u;
/** Part of the text of `node`, from `offset` on. `canonical` is that part as the writer escapes it, or null for an address, which it never escapes. */
function respell(node: Text, offset: number, part: string, canonical: string | null, keep: Keep): string {
  const spelled = new Map(node.data?.spelled?.map(item => [item.at - offset, item]));
  let out = "", index = 0;
  for (let at = 0; at < part.length;) {
    const spelling = spelled.get(at), plain = spelling?.text ?? part[at]!;
    const from = index;
    if (canonical !== null) for (const char of plain.split("")) {
      const escaped = canonical[index] === "\\" && canonical[index + 1] === char && PUNCTUATION.test(char);
      const reference = char === "&" ? undefined : /^&#(?:x[\dA-F]+|\d+);/u.exec(canonical.slice(index, index + 10))?.[0];
      index += escaped ? 2 : (reference ?? char).length;
    }
    const written = canonical === null ? plain : canonical.slice(from, index), source = spelling?.source ?? plain;
    out += source !== written && keep(node, offset + at, Boolean(spelling)) ? source : written;
    at += plain.length;
  }
  return out;
}

/** A bare address or a formula stays as typed: readers link or draw it, and escapes inside would break it. */
const text = (references: boolean, keep?: Keep): Handle => (node: Text, _parent, state, info) => {
  const parts = splitKept(node.value);
  let offset = 0;
  return parts.map((part, index) => {
    const from = offset;
    offset += part.length;
    let canonical: string | null = null;
    if (!(index % 2)) {
      const safe = state.safe(part, {
        ...info, before: index ? parts[index - 1]!.at(-1)! : info.before, after: index < parts.length - 1 ? parts[index + 1]![0]! : info.after,
        // An underscore inside a word never opens or closes emphasis.
      }).replace(/(?<=[\p{L}\p{N}])\\_(?=[\p{L}\p{N}])/gu, "_");
      canonical = references ? safe.replace(/(?<!\\)((?:\\\\)*)\\([[(])/gu, (_, before: string, mark: string) => `${before}&#${mark.charCodeAt(0)};`) : safe;
    }
    return keep ? respell(node, from, part, canonical, keep) : canonical ?? part;
  }).join("");
};

/** Spaces at the edge of a block mean nothing to a reader; a character reference would only show in the text. */
const plainEdges = (markdown: string) => markdown.replace(/^((?:#+ )?)&#x(?:20|9);[ \t]*/u, "$1 ").replace(/(?<!\\)&#x(?:20|9);$/u, " ");
const paragraph: Handle = (node, parent, state, info) => plainEdges(defaultHandlers.paragraph(node, parent, state, info));
const heading: Handle = (node, parent, state, info) => plainEdges(defaultHandlers.heading(node, parent, state, info));
const list: Handle = (node: List, parent, state, info) => {
  const { bullet, bulletOther, bulletOrdered } = state.options, marker = node.data?.marker;
  if (marker) Object.assign(state.options, node.ordered ? { bulletOrdered: marker } : { bullet: marker, bulletOther: marker === "-" ? "*" : "-" });
  const written = defaultHandlers.list(node, parent, state, info);
  Object.assign(state.options, { bullet, bulletOther, bulletOrdered });
  return written;
};
/** An address takes in the backslash of a hard break after it, so the break is written as two spaces there. */
const hardBreak = (keep?: Keep): Handle => (node: Break, parent, state, info) => {
  const written = defaultHandlers.break(node, parent, state, info);
  const siblings: RootContent[] = parent?.children ?? [];
  let last: RootContent | undefined = siblings[siblings.indexOf(node) - 1];
  while (last && "children" in last) last = last.children.at(-1);
  const canonical = written === "\\\n" && last?.type === "text" && ADDRESS_END.test(last.value) ? "  \n" : written;
  const spaces = node.data?.source;
  return spaces && canonical.endsWith("\n") && `${spaces}\n` !== canonical && keep?.(node, 0, true) ? `${spaces}\n` : canonical;
};
const link = (keep?: Keep): Handle => (node: Link, parent, state, info) => {
  const written = defaultHandlers.link(node, parent, state, info), source = node.data?.source;
  if (!source) return written;
  // All of `<address>`, or what follows the text: `](address "title")`.
  const whole = source.startsWith("<"), tail = defaultHandlers.link({ ...node, children: [] }, parent, state, info).slice(1);
  if ((whole ? written : tail) === source || !keep?.(node, 0, true)) return written;
  return whole ? source : written.slice(0, written.length - tail.length) + source;
};

/** Before a formula's closing mark an escaped "[" or "(" would open a formula; as a character reference it cannot. */
export const closesFormula = (markdown: string) => /\\[\])]/u.test(markdown);

/** `references` writes an escaped "[" or "(" as a character reference; left out, the text itself decides. */
export const treeMarkdown = (block: RootContent, keep?: Keep, references?: boolean): string => {
  const write = (references: boolean) => toMarkdown({ type: "root", children: [block] }, {
    bullet: "-", bulletOther: "*", emphasis: "*", strong: "*", fences: true, listItemIndent: "one", resourceLink: true, rule: "-",
    extensions: [gfmStrikethroughToMarkdown(), gfmTaskListItemToMarkdown()],
    handlers: { text: text(references, keep), paragraph, heading, list, break: hardBreak(keep), link: link(keep) },
  }).replace(/\n$/u, "");
  const markdown = write(references ?? false);
  return references === undefined && closesFormula(markdown) ? write(true) : markdown;
};
