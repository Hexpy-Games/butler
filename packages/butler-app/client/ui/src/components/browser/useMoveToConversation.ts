import { api } from "@/app/api";
import { appCopy } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { activeChatFromNavigation } from "@/app/utils";
import { browserCall, openConversationBrowser, type BrowserTab } from "./browserBridge";

export function useMoveToConversation(tab?: BrowserTab) {
  const navigation = useButlerStore((state) => state.navigation);
  const sessions = [...navigation.chats, ...navigation.projects.flatMap((project) => project.sessions ?? [])]
    .filter((session) => !session.archived).sort((a, b) => b.last_activity_at.localeCompare(a.last_activity_at))
    .map((session) => ({ id: session.id, title: activeChatFromNavigation(navigation, session.id).shortTitle }));
  const move = async (session: string) => {
    if (!tab) return;
    const moved = await browserCall("move", { tabId: tab.id, toGroupId: `conversation:${session}`, index: 0 });
    if (moved === tab.id) await openConversationBrowser(session, tab.id);
  };
  const create = async () => {
    const result = await api<{ session: { id: string } }>("/sessions", { method: "POST", body: JSON.stringify({ kind: "chat", title: appCopy.browser.newConversation, workspace_mode: "local" }) });
    await useButlerStore.getState().refreshNavigation();
    await move(result.session.id);
  };
  return { sessions, move, create };
}
