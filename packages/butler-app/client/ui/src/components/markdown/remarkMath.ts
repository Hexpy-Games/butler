import type { Extension as MdastExtension, Options } from "mdast-util-from-markdown";
import { matchMath } from "../../../../../../butler-protocol/src/math-delimiters";

type MicromarkExtension = NonNullable<Options["extensions"]>[number];
type Construct = Exclude<NonNullable<NonNullable<MicromarkExtension["text"]>[number]>, unknown[]>;
type Tokenizer = Construct["tokenize"];
type State = ReturnType<Tokenizer>;
type TokenType = Parameters<Parameters<Tokenizer>[0]["enter"]>[0];

/** The parts of the unified processor this plugin uses; "unified" is not a direct dependency. */
interface MarkdownProcessor {
  parser?: (document: string, file: never) => unknown;
  data(): { micromarkExtensions?: MicromarkExtension[]; fromMarkdownExtensions?: MdastExtension[] };
}

const MATH = "math" as TokenType;
const MATH_DATA = "mathData" as TokenType;
const LINE_REST = /[ \t]*(?:\r?\n|$)/y;

/** A formula as a token of its own, so Markdown never reads what is inside it. */
function mathConstruct(getSource: () => string, streaming: boolean, flow: boolean): Construct {
  return {
    name: flow ? "mathFlow" : "mathText",
    concrete: flow,
    tokenize(effects, ok, nok) {
      const offset = () => this.now().offset;
      let end = 0;
      const start: State = (code) => {
        const source = getSource();
        const math = matchMath(source, offset(), streaming);
        if (!math) return nok(code);
        end = math.end;
        LINE_REST.lastIndex = end;
        // A block formula has its lines to itself; otherwise the paragraph around it holds it.
        if (flow && !(math.display && LINE_REST.test(source))) return nok(code);
        effects.enter(MATH);
        effects.enter(MATH_DATA);
        return inside(code);
      };
      const inside: State = (code) => {
        // Negative codes above -3 are the parts of a tab; the offset moves only after its last part.
        if (offset() >= end && code !== -1) {
          effects.exit(MATH_DATA);
          effects.exit(MATH);
          return flow ? rest(code) : ok(code);
        }
        if (code === null) return nok(code);
        if (code < -2) {
          effects.exit(MATH_DATA);
          effects.enter("lineEnding");
          effects.consume(code);
          effects.exit("lineEnding");
          return lineStart;
        }
        effects.consume(code);
        return inside;
      };
      const lineStart: State = (code) => {
        if (code === null && offset() < end) return nok(code);
        effects.enter(MATH_DATA);
        return inside(code);
      };
      const rest: State = (code) => {
        if (code !== -2 && code !== -1 && code !== 32) return ok(code);
        effects.enter("whitespace");
        effects.consume(code);
        effects.exit("whitespace");
        return rest;
      };
      return start;
    },
  };
}

/** The parser extensions for formulas in `getSource()`, the text being parsed. 36 is `$`, 92 is `\`. */
export function mathSyntax(getSource: () => string, streaming = false) {
  const flow = mathConstruct(getSource, streaming, true);
  const text = mathConstruct(getSource, streaming, false);
  const extension: MicromarkExtension = { flow: { 36: flow, 92: flow }, text: { 36: text, 92: text } };
  const mdastExtension: MdastExtension = {
    enter: {
      math(token) {
        const raw = this.sliceSerialize(token);
        const { value, display, closed } = matchMath(raw, 0, streaming) ?? { value: raw, display: false, closed: false };
        this.enter({
          type: "math",
          value: raw,
          data: {
            hName: "math-formula",
            hProperties: { source: raw, value, display, closed },
            hChildren: [{ type: "text", value: raw }],
          },
        } as never, token);
      },
    },
    exit: { math(token) { this.exit(token); } },
  };
  return { extensions: [extension], mdastExtensions: [mdastExtension] };
}

/** Remark plugin: formulas become `math-formula` elements that carry their source; render them with MATH_COMPONENTS. */
export function remarkMath(this: unknown, { streaming = false }: { streaming?: boolean } = {}) {
  const processor = this as MarkdownProcessor;
  const parse = processor.parser!;
  let source = "";
  processor.parser = (document, file) => {
    source = document;
    return parse(document, file);
  };
  const syntax = mathSyntax(() => source, streaming);
  const data = processor.data();
  (data.micromarkExtensions ??= []).push(...syntax.extensions);
  (data.fromMarkdownExtensions ??= []).push(...syntax.mdastExtensions);
}
