import { Marked, Tokenizer, type Token, type Tokens } from "marked";
import { matchMath, type MathMatch } from "../../../../butler-protocol/src/math-delimiters.ts";

export interface MathToken extends Tokens.Generic { type: "math"; text: string; value: string; display: boolean; closed: boolean }

const mathToken = (raw: string, text: string, { value, display, closed }: MathMatch): MathToken => ({ type: "math", raw, text, value, display, closed });

/** The first formula in `source` at or after `from`; an escaped character starts none. */
function nextMath(source: string, from: number, open: boolean): { index: number; math: MathMatch } | null {
  for (let index = from; index < source.length; index += source[index] === "\\" ? 2 : 1) {
    if (source[index] !== "$" && source[index] !== "\\") continue;
    const math = matchMath(source, index, open);
    if (math) return { index, math };
  }
  return null;
}

/** `nextMath` for marked, which asks again after every token with a shorter rest of the same text: one search answers until its formula is passed. The start is looked at every time, since what comes before it counts and may differ. */
function mathFinder(open: boolean): (source: string) => number | undefined {
  let searched = "", found: number | undefined;
  return source => {
    if (matchMath(source, 0, open)) return 0;
    const passed = searched.length - source.length;
    if (!searched.endsWith(source) || (found !== undefined && found < passed)) {
      searched = source;
      found = nextMath(source, 0, open)?.index;
      return found;
    }
    return found === undefined ? undefined : found - passed;
  };
}

/** `masked`, marked's copy of the text with links and code blanked out, with formulas blanked out too: emphasis never starts or ends inside one. */
function hideMath(source: string, masked: string, open: boolean): string {
  const offset = masked.length - source.length;
  let hidden = masked;
  for (let next = nextMath(source, 0, open); next; next = nextMath(source, next.math.end, open)) {
    hidden = hidden.slice(0, offset + next.index) + "a".repeat(next.math.end - next.index) + hidden.slice(offset + next.math.end);
  }
  return hidden;
}

/** A display formula that has its lines to itself, or undefined. */
function mathBlock(source: string, open: boolean): MathToken | undefined {
  const indent = /^ {0,3}/.exec(source)![0].length;
  const math = matchMath(source, indent, open);
  const rest = math?.display ? /^[ \t]*(?:\n|$)/.exec(source.slice(math.end)) : null;
  return math && rest ? mathToken(source.slice(0, math.end + rest[0].length), source.slice(indent, math.end), math) : undefined;
}

function mathMarked(open: boolean): Marked {
  // marked asks once per `*`, `_` or `~` with the same `masked` and a shorter `source`, and in between for the texts nested in it.
  const hidden = new Map<string, string>();
  const hide = (source: string, masked: string) => {
    const known = hidden.get(masked);
    if (known !== undefined) return known;
    if (hidden.size >= 100) hidden.clear();
    const mask = hideMath(source, masked, open);
    hidden.set(masked, mask);
    return mask;
  };
  return new Marked({
    gfm: true,
    extensions: [{
      name: "math", level: "block",
      start(source) {
        const paragraph = source.slice(0, /\n[ \t]*\n/.exec(source)?.index);
        for (const line of paragraph.matchAll(/\n(?= {0,3}(?:\$\$|\\\[))/g)) if (mathBlock(source.slice(line.index + 1), open)) return line.index + 1;
      },
      tokenizer: source => mathBlock(source, open),
    }, {
      name: "math", level: "inline",
      start: mathFinder(open),
      tokenizer(source, tokens) {
        const before = tokens.at(-1)?.raw.slice(-1) ?? "";
        const math = matchMath(before + source, before.length, open);
        const raw = math && source.slice(0, math.end - before.length);
        return math && raw ? mathToken(raw, raw, math) : undefined;
      },
    }],
    tokenizer: {
      emStrong(source, masked, previous) { return Tokenizer.prototype.emStrong.call(this, source, hide(source, masked), previous); },
      del(source, masked, previous) { return Tokenizer.prototype.del.call(this, source, hide(source, masked), previous); },
    },
  });
}

const settled = mathMarked(false), arriving = mathMarked(true);

/** Markdown with formulas as tokens of their own; while the text is still arriving, an unclosed formula is one too. */
export function markdownTokens(text: string, streaming = false): Token[] {
  return (streaming ? arriving : settled).lexer(text);
}

export const isMath = (token: Token): token is MathToken => token.type === "math";

/** Every formula in an inline token tree. */
export function mathIn(tokens: Token[]): MathToken[] {
  return tokens.flatMap(token => isMath(token) ? [token] : mathIn((token as Tokens.Generic).tokens ?? []));
}

/** A run of text beside a display formula, without the line breaks and space at its edges. */
function trimRun(run: Token[]): Token[] {
  const blank = (token: Token) => token.type === "br" || (token.type === "text" && !(token as Tokens.Text).text.trim());
  let from = 0, to = run.length;
  while (from < to && blank(run[from]!)) from++;
  while (to > from && blank(run[to - 1]!)) to--;
  const kept = run.slice(from, to);
  const trim = (index: number, cut: (text: string) => string) => {
    const token = kept[index] as Tokens.Text | undefined;
    if (token?.type === "text") kept[index] = { ...token, text: cut(token.text) };
  };
  trim(0, text => text.trimStart());
  trim(kept.length - 1, text => text.trimEnd());
  return kept;
}

/** A paragraph's tokens split at each display formula, which gets lines of its own. */
export function mathRuns(tokens: Token[]): (Token[] | MathToken)[] {
  const runs: (Token[] | MathToken)[] = [];
  let from = 0;
  tokens.forEach((token, index) => {
    if (!isMath(token) || !token.display) return;
    runs.push(trimRun(tokens.slice(from, index)), token);
    from = index + 1;
  });
  if (!from) return [tokens];
  runs.push(trimRun(tokens.slice(from)));
  return runs.filter(run => !Array.isArray(run) || run.length > 0);
}
