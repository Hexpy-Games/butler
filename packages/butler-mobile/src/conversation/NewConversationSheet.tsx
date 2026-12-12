import { useState } from "react";
import { Platform, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Stack } from "expo-router";
import type { NavigationView } from "../../../butler-protocol/src/index.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { IconButton, icons, ListGroup, ListRow, Sheet, useHeaderOptions, useTokens } from "@/ds";
import { useAppLocale, useMobileCopy } from "@/i18n";
import { useOpenChat } from "@/split/selection";
import { useSplitLayout } from "@/split/useSplitLayout";
import { GlassCircleButton } from "./GlassCircleButton";

export function NewConversationSheet({ view }: { view: NavigationView | null }) {
  const copy = useMobileCopy();
  const appCopy = getAppCopy(useAppLocale());
  const options = useHeaderOptions();
  const t = useTokens();
  const insets = useSafeAreaInsets();
  const { split } = useSplitLayout();
  const openChat = useOpenChat();
  const [open, setOpen] = useState(false);
  const general = view?.chats.find(session => session.id === "general" && !session.archived);
  const projects = view?.projects.filter(project => !project.archived) ?? [];
  const groups = view?.space.groups ?? [];
  const start = (project?: string, group?: string) => {
    setOpen(false);
    openChat({ title: "", project, group });
  };
  const newChat = () => {
    if (!view) return;
    if (!projects.length && !groups.length) start();
    else setOpen(true);
  };
  return <>
    <Stack.Screen options={{ ...options, headerShown: false, title: copy.conversations.title }} />
    {Platform.OS === "ios" && !split ? <Stack.Toolbar placement="bottom">
      <Stack.Toolbar.Spacer />
      <Stack.Toolbar.Button icon="square.and.pencil" accessibilityLabel={appCopy.space.newChat} disabled={!view} onPress={newChat} />
    </Stack.Toolbar> : <View style={{ position: "absolute", right: t.length("--space-4"), bottom: t.length("--space-4") + insets.bottom }}>
      {Platform.OS === "ios"
        ? <GlassCircleButton systemName="square.and.pencil" icon={icons.Edit} label={appCopy.space.newChat} disabled={!view} onPress={newChat} />
        : <IconButton icon={icons.Edit} variant="default" label={appCopy.space.newChat} disabled={!view} onPress={newChat} />}
    </View>}
    <Sheet open={open} onClose={() => setOpen(false)} title={appCopy.space.newChat} cancelLabel={copy.chat.close}>
      <View style={{ gap: t.length("--space-4") }}>
        <ListGroup>
          <ListRow icon={icons.MessageSquare} title={appCopy.interfacePanels.generalChat}
            onPress={() => { setOpen(false); openChat({ id: "general", title: general?.title ?? appCopy.interfacePanels.generalChat }); }} />
          <ListRow icon={icons.Edit} title={appCopy.space.newChat} onPress={() => start()} />
        </ListGroup>
        {projects.length || groups.length ? <ListGroup>
          {projects.map(project => <ListRow key={project.id} icon={icons.Briefcase} title={project.display_name}
            onPress={() => start(project.id)} />)}
          {groups.map(group => <ListRow key={group.id} icon={icons.Folder} title={group.title}
            onPress={() => start(group.scopeProjectId ?? undefined, group.id)} />)}
        </ListGroup> : null}
      </View>
    </Sheet>
  </>;
}
