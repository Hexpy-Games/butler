/** The language a text's line breaks follow; undefined when its script does not decide (it inherits the UI language). */
export function textLang(text: string): "ko" | "ja" | "und" | undefined {
  if (/\p{Script=Hangul}/u.test(text)) return "ko";
  if (/[\p{Script=Hiragana}\p{Script=Katakana}]/u.test(text)) return "ja";
  // Han alone may be Chinese, Japanese or Hanja.
  return /\p{Script=Han}/u.test(text) ? "und" : undefined;
}
