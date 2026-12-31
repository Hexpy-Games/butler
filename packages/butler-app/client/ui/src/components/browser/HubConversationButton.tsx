import { appCopy, useAppLocale } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { activeChatFromNavigation } from "@/app/utils";
import { Button, DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger, MessageSquare, MessageSquarePlus } from "@/butler-ds";
import { publicBrowserOwner } from "./browserOwnership";
import { openConversationBrowser, useBrowserState } from "./browserBridge";

import { useMoveToConversation } from "./useMoveToConversation";

export function HubConversationButton() {
  useAppLocale();
  const navigation = useButlerStore((state) => state.navigation);
  const tab = useBrowserState((state) => state.tabs.find((item) => item.id === state.activeId));
  const { sessions, move, create } = useMoveToConversation(tab);
  const owner = tab && publicBrowserOwner(tab.owner, navigation);
  if (owner) return <Button size="xs" variant="ghost" iconStart={<MessageSquare size="sm" />}
    onClick={() => void openConversationBrowser(owner, tab?.id)}>
    {activeChatFromNavigation(navigation, owner).shortTitle}
  </Button>;
  if (tab && tab.owner !== "mine" && !owner) return null;
  return <DropdownMenu><DropdownMenuTrigger asChild>
    <Button size="xs" variant="ghost" disabled={!tab} iconStart={<MessageSquarePlus size="sm" />}>
      {appCopy.browser.moveToConversation}
    </Button>
  </DropdownMenuTrigger><DropdownMenuContent align="start">
    {sessions.map((session) => <DropdownMenuItem key={session.id} onSelect={() => void move(session.id)}>
      <MessageSquare size="sm" />{session.title}
    </DropdownMenuItem>)}
    <DropdownMenuItem onSelect={() => void create()}><MessageSquarePlus size="sm" />{appCopy.browser.newConversation}</DropdownMenuItem>
  </DropdownMenuContent></DropdownMenu>;
}
