import { View } from "react-native";
import type { ConversationMessage } from "../../../butler-protocol/src/index.ts";
import { initiatedCaption } from "../../../butler-protocol/src/initiated-caption.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { Text, useTokens } from "@/ds";
import { useAppLocale } from "@/i18n";

/** What started a reply. Only the name truncates: how many others there were stays visible. */
export function InitiatedCaption({ initiated }: { initiated: ConversationMessage["initiated"] }) {
  const copy = getAppCopy(useAppLocale());
  const t = useTokens();
  const caption = initiatedCaption(copy, initiated);
  if (!caption) return null;
  return <View style={{ flexDirection: "row", gap: t.length("--space-1") }}>
    <View style={{ flexShrink: 1 }}><Text variant="caption" tone="secondary" lines={1}>{caption.text}</Text></View>
    {caption.more ? <Text variant="caption" tone="secondary">{caption.more}</Text> : null}
  </View>;
}
