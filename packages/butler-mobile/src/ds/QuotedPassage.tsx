import { View } from "react-native";
import { useTokens } from "../design/useTokens";
import { BaseText } from "./internal/BaseText";
import { CODE_FONT } from "./internal/codeFont";
import { textStyle } from "./internal/typography";
import { Text, type TextProps } from "./Text";

export function QuotedPassage({ text, code, lines = 3 }: {
  text: string;
  code?: boolean;
  lines?: TextProps["lines"];
}) {
  const t = useTokens();
  return <View style={{ borderLeftWidth: 2, borderColor: t.color("--line-strong"), paddingLeft: t.length("--space-3") }}>
    {code
      ? <BaseText style={{ ...textStyle(t, "body"), fontFamily: CODE_FONT, color: t.color("--text-secondary") }}
        numberOfLines={lines} ellipsizeMode="tail">{text}</BaseText>
      : <Text tone="secondary" lines={lines}>{text}</Text>}
  </View>;
}
