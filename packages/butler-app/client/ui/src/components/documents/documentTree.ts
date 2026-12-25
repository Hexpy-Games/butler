import type { Break, Heading, Link, List, Nodes, Root, RootContent, Text } from "mdast";
import { fromMarkdown, type Extension, type Handle as ReadHandle } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfmStrikethroughToMarkdown } from "mdast-util-gfm-strikethrough";
import { gfmTaskListItemToMarkdown } from "mdast-util-gfm-task-list-item";
import { defaultHandlers, toMarkdown, type Handle } from "mdast-util-to-markdown";
import { gfm } from "micromark-extension-gfm";

/** How a source spells the text at `at`: `\(` for "(", `&amp;` for "&". */
export interface Spelling { at: number; text: string; source: string }
declare module "mdast" {
  interface TextData { spelled?: Spelling[] }
  /** `source` is written in place of the writer's own form. */
  interface BreakData { source?: string }
  interface LinkData { source?: string }
  /** The bullet, or the delimiter after a number. */
  interface ListData { marker?: string }
  /** The line under a setext heading. */
  interface HeadingData { marker?: string }
}

type Spelled = { type: "spelled"; value: string; source: string; position: Text["position"] };
/**
 * Reads escapes and character references as nodes of their own, then joins them with the text around them: GFM searches
 * whole runs of text for addresses and splits what it finds. So a spelling is noted by its place in all the text of the
 * document and handed to the text nodes there are after GFM.
 */
function spelledText(): [Extension, Extension] {
  const found: Spelling[] = [];
  let length = 0, next = 0;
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
      if (child.type === "spelled") found.push({ at: length, text: child.value, source: child.source });
      length += child.value.length;
      const last = joined.at(-1);
      if (last?.type === "text") { last.value += child.value; last.position = { start: last.position!.start, end: child.position!.end }; }
      else joined.push({ type: "text", value: child.value, position: child.position });
    }
    node.children = joined as never;
  };
  const hand = (node: Nodes): void => {
    if (node.type === "text") {
      const start = length;
      length += node.value.length;
      for (; next < found.length && found[next]!.at < length; next++) ((node.data ??= {}).spelled ??= []).push({ ...found[next]!, at: found[next]!.at - start });
    }
    if ("children" in node) node.children.forEach(hand);
  };
  return [{ enter: { characterEscape: enter, characterReference: enter }, transforms: [join] }, { transforms: [tree => { length = 0; hand(tree); }] }];
}

/** The one Markdown grammar the readers use (remark-gfm). */
export const parseMarkdown = (markdown: string): Root => {
  const [read, hand] = spelledText();
  return fromMarkdown(markdown, { extensions: [gfm()], mdastExtensions: [read, gfmFromMarkdown(), hand] });
};

export const URL_TEXT = /(https?:\/\/[^\s<]+|www\.[^\s<]+)/gu;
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
      const reference = char === "&" ? undefined : /^&#x[\dA-F]+;/u.exec(canonical.slice(index, index + 10))?.[0];
      index += escaped ? 2 : (reference ?? char).length;
    }
    const written = canonical === null ? plain : canonical.slice(from, index), source = spelling?.source ?? plain;
    out += source !== written && keep(node, offset + at, Boolean(spelling)) ? source : written;
    at += plain.length;
  }
  return out;
}

/** A bare address stays as typed: readers link it, and escapes inside it would break the link. */
const text = (keep?: Keep): Handle => (node: Text, _parent, state, info) => {
  const parts = node.value.split(URL_TEXT);
  let offset = 0;
  return parts.map((part, index) => {
    const from = offset;
    offset += part.length;
    const canonical = index % 2 ? null : state.safe(part, {
      ...info, before: index ? parts[index - 1]!.at(-1)! : info.before, after: index < parts.length - 1 ? parts[index + 1]![0]! : info.after,
      // An underscore inside a word never opens or closes emphasis.
    }).replace(/(?<=[\p{L}\p{N}])\\_(?=[\p{L}\p{N}])/gu, "_");
    return keep ? respell(node, from, part, canonical, keep) : canonical ?? part;
  }).join("");
};

/** Spaces at the edge of a block mean nothing to a reader; a character reference would only show in the text. */
const plainEdges = (markdown: string) => markdown.replace(/^((?:#+ )?)&#x(?:20|9);[ \t]*/u, "$1 ").replace(/(?<!\\)&#x(?:20|9);$/u, " ");
const paragraph: Handle = (node, parent, state, info) => plainEdges(defaultHandlers.paragraph(node, parent, state, info));
const heading = (keep?: Keep): Handle => (node: Heading, parent, state, info) => {
  const underline = node.data?.marker, { setext } = state.options;
  if (!underline || !keep?.(node, 0, true)) return plainEdges(defaultHandlers.heading(node, parent, state, info));
  state.options.setext = true;
  const written = defaultHandlers.heading(node, parent, state, info);
  state.options.setext = setext;
  return `${plainEdges(written.replace(/\n(?:=+|-+)$/u, ""))}\n${underline}`;
};
const list: Handle = (node: List, parent, state, info) => {
  const { bullet, bulletOther, bulletOrdered } = state.options, marker = node.data?.marker;
  if (marker) Object.assign(state.options, node.ordered ? { bulletOrdered: marker } : { bullet: marker, bulletOther: marker === "-" ? "*" : "-" });
  const written = defaultHandlers.list(node, parent, state, info);
  Object.assign(state.options, { bullet, bulletOther, bulletOrdered });
  return written;
};
const hardBreak = (keep?: Keep): Handle => (node: Break, parent, state, info) => {
  const written = defaultHandlers.break(node, parent, state, info), spaces = node.data?.source;
  return spaces && written.endsWith("\n") && keep?.(node, 0, true) ? `${spaces}\n` : written;
};
const link = (keep?: Keep): Handle => (node: Link, parent, state, info) => {
  const written = defaultHandlers.link(node, parent, state, info), source = node.data?.source;
  if (!source) return written;
  // All of `<address>`, or what follows the text: `](address "title")`.
  const whole = source.startsWith("<"), tail = defaultHandlers.link({ ...node, children: [] }, parent, state, info).slice(1);
  if ((whole ? written : tail) === source || !keep?.(node, 0, true)) return written;
  return whole ? source : written.slice(0, written.length - tail.length) + source;
};

export const treeMarkdown = (block: RootContent, keep?: Keep): string => toMarkdown({ type: "root", children: [block] }, {
  bullet: "-", bulletOther: "*", emphasis: "*", strong: "*", fences: true, listItemIndent: "one", resourceLink: true, rule: "-",
  extensions: [gfmStrikethroughToMarkdown(), gfmTaskListItemToMarkdown()],
  handlers: {
    text: text(keep), paragraph, heading: heading(keep), list, break: hardBreak(keep), link: link(keep),
  },
}).replace(/\n$/u, "");
