import type { LiteElement } from "@mathjax/src/mjs/adaptors/lite/Element.js";
import { liteAdaptor } from "@mathjax/src/mjs/adaptors/liteAdaptor.js";
import { RegisterHTMLHandler } from "@mathjax/src/mjs/handlers/html.js";
import { TeX } from "@mathjax/src/mjs/input/tex.js";
import { Configuration } from "@mathjax/src/mjs/input/tex/Configuration.js";
import type TexParser from "@mathjax/src/mjs/input/tex/TexParser.js";
import { CommandMap } from "@mathjax/src/mjs/input/tex/TokenMap.js";
import "@mathjax/src/mjs/input/tex/base/BaseConfiguration.js";
import "@mathjax/src/mjs/input/tex/ams/AmsConfiguration.js";
import "@mathjax/src/mjs/input/tex/amscd/AmsCdConfiguration.js";
import "@mathjax/src/mjs/input/tex/boldsymbol/BoldsymbolConfiguration.js";
import "@mathjax/src/mjs/input/tex/braket/BraketConfiguration.js";
import "@mathjax/src/mjs/input/tex/cancel/CancelConfiguration.js";
import "@mathjax/src/mjs/input/tex/color/ColorConfiguration.js";
import "@mathjax/src/mjs/input/tex/configmacros/ConfigMacrosConfiguration.js";
import "@mathjax/src/mjs/input/tex/enclose/EncloseConfiguration.js";
import "@mathjax/src/mjs/input/tex/extpfeil/ExtpfeilConfiguration.js";
import "@mathjax/src/mjs/input/tex/gensymb/GensymbConfiguration.js";
import "@mathjax/src/mjs/input/tex/mathtools/MathtoolsConfiguration.js";
import "@mathjax/src/mjs/input/tex/newcommand/NewcommandConfiguration.js";
import "@mathjax/src/mjs/input/tex/textcomp/TextcompConfiguration.js";
import "@mathjax/src/mjs/input/tex/textmacros/TextMacrosConfiguration.js";
import "@mathjax/src/mjs/input/tex/verb/VerbConfiguration.js";
import { mathjax } from "@mathjax/src/mjs/mathjax.js";
import { SVG } from "@mathjax/src/mjs/output/svg.js";
import { mathMacros } from "./mathMacros";

/** One unbreakable piece of a formula, sized in math ems: height above and depth below the baseline, gap the space after it. */
export interface MathPart { svg: string; width: number; height: number; depth: number; gap: number; newline: boolean }

const packages = ["base", "ams", "amscd", "boldsymbol", "braket", "cancel", "color", "configmacros", "enclose", "extpfeil",
  "gensymb", "mathtools", "newcommand", "textcomp", "textmacros", "verb", "inline-tag"];
/** Past this many ems a formula is no longer something a screen can paint. */
const MAX_SIDE = 250, MAX_AREA = 4000;
/** The widths in em of the spaces MathJax names by size at a line break. */
const NAMED_GAPS = [0, 0.111, 0.167, 0.222, 0.278, 0.333];
// Pretendard's Hangul advance at the size MathJax gives text in a formula.
const adaptor = liteAdaptor({ cjkCharWidth: 0.77 });
RegisterHTMLHandler(adaptor);
/** Every error handler gets the error last. */
const refuse = (...args: unknown[]): never => { throw args.at(-1); };

/** react-native-svg misplaces a nested <svg> (the stretched part of a brace or a tall bracket): make it a clipped, translated group. */
function clipWindow(node: LiteElement, index: number) {
  const number = (name: string) => Number(adaptor.getAttribute(node, name));
  const [x, y] = adaptor.getAttribute(node, "viewBox").split(" ").map(Number) as [number, number];
  const id = `window${index}`;
  const rect = adaptor.node("rect", { x, y, width: number("width"), height: number("height") });
  const drawing = adaptor.node("g", { "clip-path": `url(#${id})` }, adaptor.childNodes(node));
  const group = adaptor.node("g", { transform: `translate(${number("x") - x},${number("y") - y})` },
    [adaptor.node("clipPath", { id }, [rect]), drawing]);
  adaptor.replace(group, node);
}

/** MathJax repeats the source on every node; nothing here reads it. */
function dropSource(node: LiteElement) {
  adaptor.removeAttribute(node, "data-latex");
  for (const child of adaptor.childNodes(node)) if ("children" in child) dropSource(child);
}

function mathPart(svg: LiteElement): MathPart {
  const [, top, width, full] = adaptor.getAttribute(svg, "viewBox").split(" ").map((n: string) => Number(n) / 1000) as [number, number, number, number];
  adaptor.tags(svg, "svg").filter(inner => inner !== svg).forEach(clipWindow);
  if (Math.max(width, full) > MAX_SIDE || width * full > MAX_AREA) throw new Error("too large");
  dropSource(svg);
  return { svg: adaptor.outerHTML(svg), width, height: -top, depth: top + full, gap: 0, newline: false };
}

/** A `mjx-break` says what follows the part before it: a named space, any other space as a letter-spacing 1em short, or a line break. */
function addBreak(part: MathPart, node: LiteElement) {
  const size = adaptor.getAttribute(node, "size");
  const spacing = adaptor.getStyle(node, "letter-spacing");
  part.gap = size ? NAMED_GAPS[Number(size)]! : spacing ? 1 + parseFloat(spacing) : 0;
  part.newline = !!adaptor.getAttribute(node, "newline");
}

/** MathJax's own \tag lays the formula out across a page width it does not have here: the tag follows the formula instead. */
new CommandMap("inline-tag", { tag(parser: TexParser, name: unknown) {
  const star = parser.GetStar(), text = parser.GetArgument(String(name));
  parser.string = `\\qquad\\text{${star ? text : `(${text})`}}${parser.string.slice(parser.i)}`;
  parser.i = 0;
} });
Configuration.create("inline-tag", { handler: { macro: ["inline-tag"] }, priority: 1 });

/** The pieces of a formula, between which a line may break; null when MathJax cannot draw it. */
export function renderMath(value: string, display: boolean): MathPart[] | null {
  try {
    // A document per formula: the macros and labels of one never reach another.
    const page = mathjax.document("", {
      InputJax: new TeX({ packages, macros: mathMacros, formatError: refuse }),
      OutputJax: new SVG({ fontCache: "none", unknownFamily: "Pretendard-Regular" }),
      compileError: refuse,
      typesetError: refuse,
    });
    const parts: MathPart[] = [];
    for (const node of adaptor.childNodes(page.convert(value, { display }) as LiteElement) as LiteElement[]) {
      const last = parts.at(-1);
      if (adaptor.kind(node) === "svg") parts.push(mathPart(node));
      else if (last) addBreak(last, node);
    }
    return parts;
  } catch { return null; }
}
