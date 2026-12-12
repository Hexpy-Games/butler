import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { View } from "react-native";
import { SafeAreaInsetsContext, useSafeAreaInsets } from "react-native-safe-area-context";
import { useFocusEffect, useNavigation } from "expo-router";
import { ScrollEdgeEffectProvider } from "@bsky.app/expo-scroll-edge-effect";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { ConversationScreen } from "@/conversation/ConversationScreen";
import { Surface, Text, useTokens } from "@/ds";
import { useAppLocale, useMobileCopy } from "@/i18n";
import { clearOpenChat, setOpenChat } from "@/notifications/openChat";
import { ChatSelectionContext, pushChat, type ChatSelection } from "./selection";
import { useSplitLayout } from "./useSplitLayout";

export function SplitHome({ left }: { left: ReactNode }) {
  const layout = useSplitLayout();
  const t = useTokens();
  const insets = useSafeAreaInsets();
  const navigation = useNavigation();
  const [selected, setSelected] = useState<ChatSelection | null>(null);
  const context = useMemo(() => layout.split ? { selected, select: setSelected } : null, [layout.split, selected]);

  useEffect(() => {
    if (layout.split || !selected) return;
    if (navigation.isFocused()) pushChat(selected);
    setSelected(null);
  }, [layout.split, selected, navigation]);

  return <View style={{ flex: 1, flexDirection: "row" }}>
    <View style={layout.split ? { width: layout.leftWidth, paddingLeft: insets.left } : { flex: 1 }}>
      <SafeAreaInsetsContext.Provider value={layout.split ? { ...insets, left: 0, right: 0 } : insets}>
        <ChatSelectionContext.Provider value={context}>{left}</ChatSelectionContext.Provider>
      </SafeAreaInsetsContext.Provider>
    </View>
    {layout.split ? <>
      <View style={{ width: t.length("--border-hairline"), backgroundColor: layout.separatorVisible ? t.color("--line") : "transparent" }} />
      <View style={{ flex: 1 }}>
        <SafeAreaInsetsContext.Provider value={{ ...insets, left: 0 }}>
          {selected ? <RightPane selected={selected} onCreated={setSelected} /> : <NoChatPane />}
        </SafeAreaInsetsContext.Provider>
      </View>
    </> : null}
  </View>;
}

function RightPane({ selected, onCreated }: { selected: ChatSelection; onCreated(chat: ChatSelection): void }) {
  const { id } = selected;
  const copy = getAppCopy(useAppLocale());
  useFocusEffect(useCallback(() => {
    if (id === undefined) return;
    setOpenChat(id);
    return () => clearOpenChat(id);
  }, [id]));

  return <ScrollEdgeEffectProvider>
    <ConversationScreen embedded key={id ?? `new:${selected.project ?? ""}:${selected.group ?? ""}`}
      id={id} title={selected.title || (selected.project ? copy.sidebar.newProjectChat : copy.space.newChat)}
      project={selected.project} group={selected.group} initialText={selected.text}
      computerRemoved={Boolean(selected.computer_id && !selected.computer_name)} onCreated={onCreated} />
  </ScrollEdgeEffectProvider>;
}

function NoChatPane() {
  const t = useTokens();
  const copy = useMobileCopy();
  return <Surface variant="conversation" grow edges={["top", "bottom", "right"]}>
    <View style={{ flex: 1, alignItems: "center", justifyContent: "center", padding: t.length("--space-4") }}>
      <Text tone="secondary" align="center">{copy.conversations.noneSelected}</Text>
    </View>
  </Surface>;
}
