import { appCopy } from "@/app/copy";
import { nativeShortcutModifier } from "@/app/nativeNotifications";
import { DropdownMenuItem, DropdownMenuSeparator, DropdownMenuShortcut, DropdownMenuSub, DropdownMenuSubContent, DropdownMenuSubTrigger, MessageSquare, MessageSquarePlus } from "@/butler-ds";
import { browserCall, type BrowserTab } from "./browserBridge";
import { useBookmark } from "./libraryStore";
import { PointMenu } from "./PointMenu";
import { toggleBookmark } from "./toggleBookmark";
import { useMoveToConversation } from "./useMoveToConversation";

export function TabMenu({ tab, tabs, closedOwners, x, y, element, onClose }: {
  tab: BrowserTab; tabs: BrowserTab[]; closedOwners: string[]; x: number; y: number; element: HTMLElement; onClose: () => void;
}) {
  const copy = appCopy.browser, menu = copy.menu;
  const { sessions, move, create } = useMoveToConversation(tab);
  const bookmark = useBookmark(tab.url);
  const peers = tabs.filter((item) => item.owner === tab.owner);
  const closable = (item: BrowserTab) => !item.busy && !item.inUse;
  const modifier = nativeShortcutModifier(), mac = modifier === "⌘";
  const call = (op: string, value?: unknown) => void browserCall(op, { id: tab.id, value });
  return <PointMenu x={x} y={y} onClose={onClose} onClosed={() => { if (element.isConnected && document.activeElement === document.body) element.focus({ preventScroll: true }); }}>
    <DropdownMenuItem disabled={!tab.url || tab.busy || tab.inUse} onSelect={() => call("reload")}>
      {copy.reload}<DropdownMenuShortcut>{mac ? "⌘R" : "Ctrl+R"}</DropdownMenuShortcut>
    </DropdownMenuItem>
    <DropdownMenuItem disabled={!tab.url} onSelect={() => call("tab.duplicate")}>{menu.duplicate}</DropdownMenuItem>
    <DropdownMenuItem onSelect={() => call("tab.new-beside")}>{menu.newBeside}</DropdownMenuItem>
    <DropdownMenuItem disabled={!tab.url} onSelect={() => call("tab.mute", !tab.muted)}>{tab.muted ? menu.unmute : menu.mute}</DropdownMenuItem>
    <DropdownMenuSeparator />
    <DropdownMenuItem disabled={!tab.url} onSelect={() => toggleBookmark(tab, bookmark)}>{bookmark ? menu.removeBookmark : copy.bookmarkAdd}</DropdownMenuItem>
    <DropdownMenuItem disabled={!tab.url} onSelect={() => void navigator.clipboard.writeText(tab.url)}>{menu.copyAddress}</DropdownMenuItem>
    {tab.owner === "mine" ? <DropdownMenuSub>
      <DropdownMenuSubTrigger disabled={!tab.url}>{copy.moveToConversation}</DropdownMenuSubTrigger>
      <DropdownMenuSubContent>
        {sessions.map(({ id, title }) => <DropdownMenuItem key={id} onSelect={() => void move(id)}>
          <MessageSquare size="sm" />{title}
        </DropdownMenuItem>)}
        <DropdownMenuItem onSelect={() => void create()}><MessageSquarePlus size="sm" />{copy.newConversation}</DropdownMenuItem>
      </DropdownMenuSubContent>
    </DropdownMenuSub> : <DropdownMenuItem disabled={!tab.url} onSelect={() => void browserCall("move", { tabId: tab.id, toGroupId: "mine", index: 0 })}>
      {menu.moveToMyTabs}
    </DropdownMenuItem>}
    <DropdownMenuSeparator />
    <DropdownMenuItem onSelect={() => call("close")}>{copy.closeTab}<DropdownMenuShortcut>{mac ? "⌘W" : "Ctrl+W"}</DropdownMenuShortcut></DropdownMenuItem>
    <DropdownMenuItem disabled={!peers.some((item) => item.id !== tab.id && closable(item))} onSelect={() => call("tab.close-many", "others")}>{menu.closeOthers}</DropdownMenuItem>
    <DropdownMenuItem disabled={!peers.slice(peers.indexOf(tab) + 1).some(closable)} onSelect={() => call("tab.close-many", "right")}>{menu.closeRight}</DropdownMenuItem>
    <DropdownMenuItem disabled={!closedOwners.includes(tab.owner)} onSelect={() => void browserCall("tab.reopen", { owner: tab.owner })}>
      {menu.reopen}<DropdownMenuShortcut>{mac ? "⇧⌘T" : "Ctrl+Shift+T"}</DropdownMenuShortcut>
    </DropdownMenuItem>
  </PointMenu>;
}
