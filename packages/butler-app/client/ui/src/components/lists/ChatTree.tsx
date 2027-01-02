import { appCopy } from "@/app/copy";
import { listChats, matchesFilter, useLists } from "@/app/lists";
import { projectSpace, spaceChildren, type SpaceRowData } from "@/app/space/projection";
import { useButlerStore } from "@/app/store";
import { CollapsibleList, NavListHeading } from "@/butler-ds";
import { SpaceDropScope } from "../space/SpaceDropScope";
import { SpaceRootDrop } from "../space/SpaceRootDrop";
import { SpaceRow } from "../space/SpaceRow";
import { ListEmpty } from "./ChatList";
import { ChatRow } from "./ChatRow";

/** The person's own groups, in their own order. */
export function ChatTree() {
  const rows = useButlerStore(s => projectSpace(s.navigation));
  return <SpaceDropScope enabled ariaLabel={appCopy.space.conversationList}>
    <CollapsibleList scope="groups">
      {spaceChildren(rows, null).filter(row => !row.project).map(row => row.session
        ? <ChatRow key={row.node.key} row={row} sortable /> : <SpaceRow key={row.node.key} rowKey={row.node.key} />)}
    </CollapsibleList>
    <SpaceRootDrop rows={rows} />
  </SpaceDropScope>;
}

/** The conversations a filter leaves, under the groups that hold them. */
export function ChatGroups() {
  const rows = useButlerStore(s => projectSpace(s.navigation));
  const filter = useLists(s => s.filter);
  const groups = new Map<string, SpaceRowData[]>();
  for (const row of listChats(rows)) {
    if (!matchesFilter(filter, row.pinned, [row.session])) continue;
    const parent = row.node.parentKey ?? "";
    groups.set(parent, [...groups.get(parent) ?? [], row]);
  }
  if (!groups.size) return <ListEmpty />;
  return <nav aria-label={appCopy.space.conversationList}>
    {[...groups].map(([parent, chats]) => <section key={parent}>
      <NavListHeading>{rows.get(parent)?.title ?? appCopy.lists.chats}</NavListHeading>
      {chats.map(row => <ChatRow key={row.node.key} row={row} />)}
    </section>)}
  </nav>;
}
