import { textLang } from "../../lib/textLang";
import type { HastNode } from "./streamingReveal";

const TEXT_BLOCKS = new Set(["p", "h1", "h2", "h3", "h4", "h5", "h6", "li", "th", "td"]);

/** Sets each text block's own `lang`; a nested block's text counts only for that block. */
function markTextLang(node: HastNode): string {
  if (node.type === "text") return node.value ?? "";
  if (node.tagName === "pre") return "";
  const text = (node.children ?? []).map(markTextLang).join("");
  if (!TEXT_BLOCKS.has(node.tagName ?? "")) return text;
  const lang = textLang(text);
  if (lang) node.properties = { ...node.properties, lang };
  return "";
}

/** Rehype plugin: line breaks follow each block's text, not the UI language. */
export function rehypeTextLang() {
  return (tree: HastNode) => { markTextLang(tree); };
}
