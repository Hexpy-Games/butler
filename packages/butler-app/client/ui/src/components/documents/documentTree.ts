import type { Literal, Root, RootContent } from "mdast";
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfmStrikethroughToMarkdown } from "mdast-util-gfm-strikethrough";
import { gfmTaskListItemToMarkdown } from "mdast-util-gfm-task-list-item";
import { defaultHandlers, toMarkdown, type Handle } from "mdast-util-to-markdown";
import { gfm } from "micromark-extension-gfm";
import { matchMath } from "../../../../../../butler-protocol/src/math-delimiters";
import { mathSyntax } from "../markdown/remarkMath";

declare module "mdast" {
  /** A formula; `value` is its source with the delimiters. */
  interface Formula extends Literal { type: "math" }
  interface PhrasingContentMap { math: Formula }
  interface RootContentMap { math: Formula }
}

/** The one Markdown grammar the readers use (remark-gfm and formulas). */
export const parseMarkdown = (markdown: string): Root => {
  const math = mathSyntax(() => markdown);
  return fromMarkdown(markdown, { extensions: [gfm(), ...math.extensions], mdastExtensions: [gfmFromMarkdown(), ...math.mdastExtensions] });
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
/** A bare address or a formula stays as typed: readers link or draw it, and escapes inside would break it. */
const text = (references: boolean): Handle => (node, _parent, state, info) => {
  const parts = splitKept(String(node.value));
  return parts.map((part, index) => {
    if (index % 2) return part;
    const safe = state.safe(part, {
      ...info, before: index ? parts[index - 1]!.at(-1)! : info.before, after: index < parts.length - 1 ? parts[index + 1]![0]! : info.after,
      // An underscore inside a word never opens or closes emphasis.
    }).replace(/(?<=[\p{L}\p{N}])\\_(?=[\p{L}\p{N}])/gu, "_");
    return references ? safe.replace(/(?<!\\)((?:\\\\)*)\\([[(])/gu, (_, before: string, mark: string) => `${before}&#${mark.charCodeAt(0)};`) : safe;
  }).join("");
};

/** Spaces at the edge of a block mean nothing to a reader; a character reference would only show in the text. */
const plainEdges = (markdown: string) => markdown.replace(/^((?:#+ )?)&#x(?:20|9);[ \t]*/u, "$1 ").replace(/(?<!\\)&#x(?:20|9);$/u, " ");
const paragraph: Handle = (node, parent, state, info) => plainEdges(defaultHandlers.paragraph(node, parent, state, info));
const heading: Handle = (node, parent, state, info) => plainEdges(defaultHandlers.heading(node, parent, state, info));
/** An address takes in the backslash of a hard break after it, so the break is written as two spaces there. */
const lineBreak: Handle = (node, parent, state, info) => {
  const written = defaultHandlers.break(node, parent, state, info);
  const siblings: RootContent[] = parent?.children ?? [];
  let last: RootContent | undefined = siblings[siblings.indexOf(node) - 1];
  while (last && "children" in last) last = last.children.at(-1);
  return written === "\\\n" && last?.type === "text" && ADDRESS_END.test(last.value) ? "  \n" : written;
};

export const treeMarkdown = (block: RootContent, bullet: "-" | "*" = "-"): string => {
  const write = (references: boolean) => toMarkdown({ type: "root", children: [block] }, {
    bullet, bulletOther: bullet === "-" ? "*" : "-", emphasis: "*", strong: "*", fences: true, listItemIndent: "one", resourceLink: true, rule: "-",
    extensions: [gfmStrikethroughToMarkdown(), gfmTaskListItemToMarkdown()], handlers: { text: text(references), paragraph, heading, break: lineBreak },
  }).replace(/\n$/u, "");
  // Before a formula's closing mark an escaped "[" or "(" would open a formula; as a character reference it cannot.
  const markdown = write(false);
  return /\\[\])]/u.test(markdown) ? write(true) : markdown;
};
