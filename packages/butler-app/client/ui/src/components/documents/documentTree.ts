import type { Root, RootContent } from "mdast";
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfmStrikethroughToMarkdown } from "mdast-util-gfm-strikethrough";
import { gfmTaskListItemToMarkdown } from "mdast-util-gfm-task-list-item";
import { defaultHandlers, toMarkdown, type Handle } from "mdast-util-to-markdown";
import { gfm } from "micromark-extension-gfm";

/** The one Markdown grammar the readers use (remark-gfm). */
export const parseMarkdown = (markdown: string): Root => fromMarkdown(markdown, { extensions: [gfm()], mdastExtensions: [gfmFromMarkdown()] });

export const URL_TEXT = /(https?:\/\/[^\s<]+|www\.[^\s<]+)/gu;
/** A bare address stays as typed: readers link it, and escapes inside it would break the link. */
const text: Handle = (node, _parent, state, info) => {
  const parts = String(node.value).split(URL_TEXT);
  return parts.map((part, index) => index % 2 ? part : state.safe(part, {
    ...info, before: index ? parts[index - 1]!.at(-1)! : info.before, after: index < parts.length - 1 ? parts[index + 1]![0]! : info.after,
    // An underscore inside a word never opens or closes emphasis.
  }).replace(/(?<=[\p{L}\p{N}])\\_(?=[\p{L}\p{N}])/gu, "_")).join("");
};

/** Spaces at the edge of a block mean nothing to a reader; a character reference would only show in the text. */
const plainEdges = (markdown: string) => markdown.replace(/^((?:#+ )?)&#x(?:20|9);[ \t]*/u, "$1 ").replace(/(?<!\\)&#x(?:20|9);$/u, " ");
const paragraph: Handle = (node, parent, state, info) => plainEdges(defaultHandlers.paragraph(node, parent, state, info));
const heading: Handle = (node, parent, state, info) => plainEdges(defaultHandlers.heading(node, parent, state, info));

export const treeMarkdown = (block: RootContent, bullet: "-" | "*" = "-"): string => toMarkdown({ type: "root", children: [block] }, {
  bullet, bulletOther: bullet === "-" ? "*" : "-", emphasis: "*", strong: "*", fences: true, listItemIndent: "one", resourceLink: true, rule: "-",
  extensions: [gfmStrikethroughToMarkdown(), gfmTaskListItemToMarkdown()], handlers: { text, paragraph, heading },
}).replace(/\n$/u, "");
