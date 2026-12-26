import { Fragment, memo, useState } from "react";
import { Platform, ScrollView, View, type TextStyle } from "react-native";
import { SvgXml } from "react-native-svg";
import { BaseText } from "../internal/BaseText";
import { Text, type TextTone } from "../Text";
import type { MathToken } from "./markdownMath";
import type { MathPart } from "./mathRenderer";

/** The text around a formula: fontSize and lineHeight before the system text size, `scale` the system text size. */
export interface MathFont { fontSize: number; lineHeight: number; scale: number; color: string }

/** Pretendard's ascent and descent per font size. */
const ASCENT = 1950 / 2048, DESCENT = 494 / 2048;
/** The desktop's KaTeX size. */
const MATH_EM = 1.21;
/** iOS puts an inline view on the descent line of UIKit's default font (Helvetica 12) at the bottom of the line; Android on the baseline. */
const IOS_VIEW_DESCENT = 2.76;

/** An arriving answer is parsed again on every update; the limit is well above the formulas of one screen's texts. */
const drawn = new Map<string, MathPart[] | null>();

export function drawMath(token: MathToken): MathPart[] | null {
  if (!token.closed) return null;
  const key = `${token.display}${token.value}`;
  const known = drawn.get(key);
  if (known !== undefined) return known;
  // Required here so MathJax runs only from the first formula on.
  const { renderMath } = require("./mathRenderer") as typeof import("./mathRenderer");
  const parts = renderMath(token.value, token.display);
  if (drawn.size >= 1000) drawn.clear();
  drawn.set(key, parts);
  return parts;
}

/** The line height that holds `parts`, and how much of it above and below the text's own line they leave unused. */
export function mathRoom(parts: MathPart[], font: MathFont): { lineHeight: number; above: number; below: number } {
  if (!parts.length) return { lineHeight: font.lineHeight, above: 0, below: 0 };
  const { fontSize } = font;
  const lead = (font.lineHeight - (ASCENT + DESCENT) * fontSize) / 2;
  const reach = (side: "height" | "depth") => Math.max(...parts.map(part => part[side])) * MATH_EM * fontSize;
  const overAbove = Math.max(0, reach("height") - (lead + ASCENT * fontSize));
  const overBelow = Math.max(0, reach("depth") - (lead + DESCENT * fontSize));
  const over = Math.max(overAbove, overBelow);
  return { lineHeight: font.lineHeight + 2 * over, above: over - overAbove, below: over - overBelow };
}

const Part = memo(function Part({ part, fontSize, lineHeight, scale, color, display }: MathFont & { part: MathPart; display: boolean }) {
  // Wider than the text: only then it takes touches of its own, to scroll.
  const [scrolls, setScrolls] = useState(false);
  const em = fontSize * scale * MATH_EM;
  const rise = Platform.OS === "ios"
    ? (DESCENT * fontSize + (lineHeight - (ASCENT + DESCENT) * fontSize) / 2) * scale - IOS_VIEW_DESCENT : 0;
  // Whole points: react-native-svg re-centres a drawing whose box is rounded.
  const width = Math.ceil(part.width * em), above = Math.ceil(part.height * em), below = Math.ceil(part.depth * em);
  const height = Math.max(1, above + below);
  const viewBox = [0, -above, width, height].map(n => n * 1000 / em).join(" ");
  const drawing = <SvgXml xml={part.svg} viewBox={viewBox} width={width} height={height} color={color} />;
  return <View pointerEvents={scrolls ? "auto" : "none"}
    style={{ width: (part.width + part.gap) * em, height: ASCENT * fontSize * scale, maxWidth: display ? undefined : "100%" }}>
    {/* An inline view gets no layout event itself, the views in it do. */}
    <View style={{ position: "absolute", left: 0, right: part.gap * em, bottom: rise - below }}
      onLayout={display ? undefined : event => setScrolls(event.nativeEvent.layout.width < part.width * em - 1)}>
      {scrolls ? <ScrollView horizontal alwaysBounceHorizontal={false}>{drawing}</ScrollView> : drawing}
    </View>
  </View>;
});

const hidden: TextStyle = { fontSize: 0.01, letterSpacing: 0, color: "transparent" };

/** Formula source on one line, as TeX reads it: a newline is a space, and so is a comment, which ends with its line. A newline in the hidden source would add an empty line. */
const oneLine = (source: string) => source.replace(/(\\.)|%.*\n[ \t]*|\n/g, (_, escaped?: string) => escaped ?? " ");

/** A formula inside a DS text; `font.lineHeight` is the line height that text really has. */
export function MathInline({ token, font, display = false }: { token: MathToken; font: MathFont; display?: boolean }) {
  const parts = drawMath(token);
  if (!parts?.length) return <BaseText selectable>{token.text}</BaseText>;
  return <>
    {/* The invisible source is what a copied selection, the Copy menu of a long press and a screen reader get, and it gives the paragraph its line height when the formula comes first. */}
    <BaseText selectable style={hidden}>{oneLine(token.text)}</BaseText>
    {parts.map((part, index) => <Fragment key={index}>
      <Part part={part} {...font} display={display} />
      {/* A line that starts with a formula needs a character for its line height. */}
      {part.newline ? <><BaseText selectable>{"\n"}</BaseText><BaseText selectable style={hidden}>{" "}</BaseText></> : null}
    </Fragment>)}
  </>;
}

/** A display formula on lines of its own, centred, scrolling sideways when wider than the text. */
export function MathBlock({ token, font, tone }: { token: MathToken; font: MathFont; tone: TextTone }) {
  const parts = drawMath(token);
  if (!parts) return <Text selectable tone={tone}>{token.text}</Text>;
  const { lineHeight, above, below } = mathRoom(parts, font);
  return <ScrollView horizontal alwaysBounceHorizontal={false} style={{ flexGrow: 0 }}
    contentContainerStyle={{ minWidth: "100%", justifyContent: "center" }}>
    <View style={{ marginTop: -above * font.scale, marginBottom: -below * font.scale }}>
      <Text selectable tone={tone} lineHeight={lineHeight}><MathInline token={token} font={{ ...font, lineHeight }} display /></Text>
    </View>
  </ScrollView>;
}
