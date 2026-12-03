import type { ReactNode } from "react";
import { ScrollView, View } from "react-native";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { useConversation } from "@/conversation/live";
import { Button, ButtonGroup, Spinner, Text, useTokens } from "@/ds";
import { useAppLocale, useMobileCopy } from "@/i18n";

export function ViewerState({ children }: { children: ReactNode }) {
  const t = useTokens();
  const gutter = t.length("--adaptive-page-gutter");
  return <ScrollView contentInsetAdjustmentBehavior="automatic" contentContainerStyle={{ padding: gutter, gap: t.length("--space-4") }}>
    {children}
  </ScrollView>;
}

export function ViewerLoading() {
  const { access, lost, problem } = useConversation();
  const S = getAppCopy(useAppLocale()).settings, M = useMobileCopy();
  const offline = M.problems[problem ?? "unreachable"];
  if (!access && lost) return <ViewerState><Text tone="danger">{offline}</Text></ViewerState>;
  return <View style={{ flex: 1, alignItems: "center", justifyContent: "center" }}><Spinner label={S.sectionState.loading} /></View>;
}

export function ViewerFailed({ message, onRetry }: { message: string; onRetry: () => void }) {
  const { lost, problem } = useConversation();
  const S = getAppCopy(useAppLocale()).settings, M = useMobileCopy();
  const offline = M.problems[problem ?? "unreachable"];
  return <ViewerState>
    <Text tone="danger">{lost ? offline : message}</Text>
    <ButtonGroup><Button variant="secondary" label={S.sectionState.retry} onPress={onRetry} /></ButtonGroup>
  </ViewerState>;
}
