/** One math formula found in Markdown source; `end` is the offset just past its closing delimiter. */
export interface MathMatch { end: number; value: string; display: boolean; closed: boolean }

const PAIRS = [["$$", "$$", true], ["\\[", "\\]", true], ["\\(", "\\)", false]] as const;
const BLANK_LINE = /\r?\n[ \t]*(?:\r?\n|$)/g;
/** `$…$` stays on one line, touches its content on both sides and is not followed by a word or an amount. */
const DOLLAR = /\$(?!\s)((?:\\[^`\n]|[^\\$`\n])*(?:\\[^`\s]|[^\\$`\s]))\$(?![A-Za-z0-9$])/y;

/**
 * The formula that starts at `start`, or null. Every Markdown renderer asks this
 * one rule, before its own syntax. Like TeX, a formula never crosses a blank line;
 * it never holds a backtick either, so a stray delimiter cannot swallow code.
 * `open` also accepts a `$$`, `\[` or `\(` whose closing delimiter has not arrived.
 */
export function matchMath(source: string, start: number, open = false): MathMatch | null {
  const pair = PAIRS.find(([opening]) => source.startsWith(opening, start));
  if (!pair) {
    if (source[start] !== "$" || /[A-Za-z0-9$\\]/.test(source[start - 1] ?? "")) return null;
    DOLLAR.lastIndex = start;
    const found = DOLLAR.exec(source);
    return found ? { end: DOLLAR.lastIndex, value: found[1]!, display: false, closed: true } : null;
  }
  const [, closing, display] = pair;
  BLANK_LINE.lastIndex = start;
  const limit = BLANK_LINE.exec(source)?.index ?? source.length;
  let close = start + 2;
  while (close < limit && !source.startsWith(closing, close)) close += source[close] === "\\" ? 2 : 1;
  const closed = close < limit;
  const value = source.slice(start + 2, closed ? close : limit).trim();
  if (value.includes("`")) return null;
  if (!closed) return open ? { end: limit, value, display, closed } : null;
  // `\[label\](url)` is an escaped link, not a formula.
  if (!value || (closing === "\\]" && /[([:]/.test(source[close + 2] ?? ""))) return null;
  return { end: close + 2, value, display, closed };
}
