import { useMemo } from "react";
import { Linking, ScrollView, useWindowDimensions, View } from "react-native";
import type { Token, Tokens } from "marked";
import { RADIUS } from "../design/tokens";
import { useTokens } from "../design/useTokens";
import { CODE_FONT } from "./internal/codeFont";
import { BaseText } from "./internal/BaseText";
import { fontFace, textStyle, toneColors, variantMaxScale, weightValue, type TextVariant, type WeightName } from "./internal/typography";
import { isMath, markdownTokens, mathIn, mathRuns, type MathToken } from "./math/markdownMath";
import { drawMath, MathBlock, MathInline, mathRoom, type MathFont } from "./math/MathFormula";
import { Text, type TextTone } from "./Text";

export function Markdown({ text, streaming }: { text: string; streaming?: boolean }) {
  const tokens = useMemo(() => markdownTokens(text, streaming), [text, streaming]);
  return <Blocks tokens={tokens} />;
}

export function CodeBlock({ code, inset, tone = "primary" }: { code: string; inset?: boolean; tone?: TextTone }) {
  const t = useTokens();
  return <View style={{ backgroundColor: t.color(inset ? "--color-surface-base" : "--color-surface-raised-opaque"), borderRadius: t.length(RADIUS), padding: t.length("--space-3") }}>
    <ScrollView horizontal style={{ flexGrow: 0 }}><BaseText selectable style={{ ...textStyle(t, "body"),
      fontFamily: CODE_FONT, fontSize: t.length("--typo-code-size"), lineHeight: t.length("--typo-code-line-height"),
      color: t.color(toneColors[tone === "inherit" ? "primary" : tone]),
    }}>{code}</BaseText></ScrollView>
  </View>;
}

function useMathFont(tone: TextTone, variant: TextVariant = "body", weight?: WeightName): MathFont {
  const t = useTokens();
  const { fontScale } = useWindowDimensions();
  const style = textStyle(t, variant, weight);
  return {
    fontSize: style.fontSize!, lineHeight: style.lineHeight!, scale: Math.min(fontScale, variantMaxScale(variant)),
    color: t.color(toneColors[tone === "inherit" ? "primary" : tone]),
  };
}

/** A DS text of inline tokens, its lines tall enough for the formulas in it. */
function InlineText({ tokens, tone, variant = "body", weight }: { tokens: Token[]; tone: TextTone; variant?: TextVariant; weight?: WeightName }) {
  const font = useMathFont(tone, variant, weight);
  const { lineHeight } = mathRoom(mathIn(tokens).flatMap(token => drawMath(token) ?? []), font);
  return <Text selectable tone={tone} variant={variant} weight={weight} lineHeight={lineHeight}>
    <Inline tokens={tokens} font={{ ...font, lineHeight }} />
  </Text>;
}

function DisplayMath({ token, tone }: { token: MathToken; tone: TextTone }) {
  return <MathBlock token={token} font={useMathFont(tone)} tone={tone} />;
}

function Inline({ tokens, font }: { tokens: Token[]; font: MathFont }) {
  const t = useTokens();
  return tokens.map((generic, index) => {
    if (isMath(generic)) return <MathInline key={index} token={generic} font={font} />;
    const token = generic as Tokens.Generic;
    const inside = (font: MathFont) => token.tokens ? <Inline tokens={token.tokens} font={font} /> : token.text ?? token.raw;
    const children = inside(font);
    switch (token.type) {
      case "br": return "\n";
      case "strong": return <BaseText key={index} selectable style={{ fontFamily: fontFace(weightValue(t, "semibold")) }}>{children}</BaseText>;
      case "em": return <BaseText key={index} selectable style={{ fontStyle: "italic" }}>{children}</BaseText>;
      case "codespan": return <BaseText key={index} selectable style={{ fontFamily: CODE_FONT, backgroundColor: t.color("--color-surface-raised-opaque") }}>{token.text}</BaseText>;
      case "del": return <BaseText key={index} selectable style={{ textDecorationLine: "line-through" }}>{children}</BaseText>;
      case "link":
      case "image": {
        const href = token.href as string;
        const allowed = /^https?:/i.test(href);
        return <BaseText key={index} selectable accessibilityRole={allowed ? "link" : undefined}
          style={allowed ? { color: t.color("--accent-text") } : undefined}
          onPress={allowed ? () => { void Linking.openURL(href); } : undefined}>
          {token.type === "image" ? token.text : allowed ? inside({ ...font, color: t.color("--accent-text") }) : children}
        </BaseText>;
      }
      default: return <BaseText key={index} selectable>{children}</BaseText>;
    }
  });
}

function Blocks({ tokens, tone = "primary" }: { tokens: Token[]; tone?: TextTone }) {
  const t = useTokens();
  return <View style={{ gap: t.length("--space-3") }}>
    {tokens.filter(token => token.type !== "space").map((token, index) => <Block key={index} token={token} tone={tone} />)}
  </View>;
}

function Block({ token, tone }: { token: Token; tone: TextTone }) {
  const t = useTokens();
  switch (token.type) {
    case "space": return null;
    case "paragraph":
    case "text": {
      if (!token.tokens) return <Text selectable tone={tone}>{token.text}</Text>;
      const runs = mathRuns(token.tokens);
      if (runs.length === 1 && Array.isArray(runs[0])) return <InlineText tokens={runs[0]} tone={tone} />;
      return <View style={{ gap: t.length("--space-3") }}>
        {runs.map((run, index) => Array.isArray(run) ? <InlineText key={index} tokens={run} tone={tone} />
          : <DisplayMath key={index} token={run} tone={tone} />)}
      </View>;
    }
    case "math": return <DisplayMath token={token as MathToken} tone={tone} />;
    case "heading": return <InlineText tokens={token.tokens ?? []} tone={tone} variant={token.depth === 1 ? "h3" : token.depth === 2 ? "h4" : "h5"} />;
    case "list": return <View style={{ gap: t.length("--space-3"), paddingLeft: t.length("--space-4") }}>
      {(token as Tokens.List).items.map((item, index) => <View key={index} style={{ flexDirection: "row" }}>
        <View style={{ width: t.length("--space-6") }}>
          <Text selectable tone={tone}>{token.ordered ? `${Number(token.start) + index}.` : "•"}</Text>
        </View>
        <View style={{ flexGrow: 1, flexShrink: 1 }}><Blocks tokens={item.tokens} tone={tone} /></View>
      </View>)}
    </View>;
    case "code": return <CodeBlock code={token.text} tone={tone} />;
    case "blockquote": return <View style={{ borderLeftWidth: t.length("--border-hairline") * 3,
      borderColor: t.color("--color-border-strong"), paddingLeft: t.length("--space-3") }}>
      <Blocks tokens={token.tokens ?? []} tone="secondary" />
    </View>;
    case "hr": return <View style={{ height: t.length("--border-hairline"), backgroundColor: t.color("--color-border-strong") }} />;
    case "table": return <Table token={token as Tokens.Table} tone={tone} />;
    default: return <Text selectable tone={tone}>{token.raw}</Text>;
  }
}

function Table({ token, tone }: { token: Tokens.Table; tone: TextTone }) {
  const t = useTokens();
  const line = { width: t.length("--border-hairline"), color: t.color("--color-border-strong") };
  return <ScrollView horizontal style={{ flexGrow: 0 }}><View style={{ flexDirection: "row", borderTopWidth: line.width, borderLeftWidth: line.width, borderColor: line.color }}>
    {token.header.map((header, column) => <View key={column}>
      {[header, ...token.rows.map(row => row[column])].map((cell, row) => <View key={row}
        style={{ padding: t.length("--space-2"), borderRightWidth: line.width, borderBottomWidth: line.width, borderColor: line.color }}>
        <InlineText tokens={cell.tokens} tone={tone} weight={row === 0 ? "semibold" : undefined} />
      </View>)}
    </View>)}
  </View></ScrollView>;
}

/** The words of a Markdown text without its syntax, on one line (list previews). */
export function markdownPlainText(text: string): string {
  const words = (tokens: Token[]): string => tokens.map((generic) => {
    const token = generic as Tokens.Generic;
    if (token.type === "list") return words((token as Tokens.List).items);
    if (token.type === "code" || token.type === "codespan") return token.text;
    if (token.tokens) return words(token.tokens);
    return token.type === "space" || token.type === "hr" ? " " : token.text ?? "";
  }).join(" ");
  return words(markdownTokens(text)).replace(/\s+/g, " ").trim();
}
