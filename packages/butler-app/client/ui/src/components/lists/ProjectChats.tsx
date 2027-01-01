import { useState } from "react";
import { appCopy } from "@/app/copy";
import { nestedChatIds, useCanonSidebarState } from "@/app/canonSidebarState";
import { matchesFilter, useLists } from "@/app/lists";
import { useOrganization } from "@/app/space/organization";
import { projectSpace, spaceChildren, type SpaceRowData } from "@/app/space/projection";
import { routeActiveChatId } from "@/app/space/routeActive";
import { lastWaiting } from "@/app/space/unread";
import { useButlerStore } from "@/app/store";
import { CollapsibleList, IconButton, NavListAdd, NavListGroup, Plus } from "@/butler-ds";
import { SidebarSessionLoadMore } from "../layout/SidebarSessionLoadMore";
import { SpaceDropScope } from "../space/SpaceDropScope";
import { SpaceRow } from "../space/SpaceRow";
import { ChatRow } from "./ChatRow";

const PAGE = 20;

/** A project's conversations that no 과제 holds, in the person's order, with their groups. */
export function ProjectChats({ row }: { row: SpaceRowData }) {
  const key = row.node.key, id = row.node.entityId;
  const sidebar = useCanonSidebarState(s => s.projects[id]);
  const rows = useButlerStore(s => projectSpace(s.navigation));
  const active = useButlerStore(routeActiveChatId);
  const filter = useLists(s => s.inside);
  const revealed = useOrganization(s => s.revealPath);
  const [count, setCount] = useState(PAGE);
  const whole = filter === "open" || filter === "all";
  const nested = nestedChatIds(sidebar);
  const children = spaceChildren(rows, key).filter(child => !nested.has(child.node.entityId)
    && (whole || (child.session && matchesFilter(filter, child.pinned, [child.session]))));
  if (!whole && !children.length) return null;
  const limit = Math.max(count, children.findIndex(child => child.node.entityId === active || revealed.includes(child.node.key)) + 1,
    lastWaiting(rows, children) + 1);
  const create = () => useButlerStore.getState().openNewProjectChat(id);
  return <NavListGroup title={appCopy.lists.chats} actions={<IconButton label={appCopy.space.newChat} onClick={create}><Plus /></IconButton>}>
    <SpaceDropScope enabled={whole} ariaLabel={appCopy.space.conversationList}>
      <CollapsibleList scope={`${key}:${filter}`}>
        {children.slice(0, limit).map(child => child.session
          ? <ChatRow key={child.node.key} row={child} sortable={whole} />
          : <SpaceRow key={child.node.key} rowKey={child.node.key} />)}
      </CollapsibleList>
    </SpaceDropScope>
    {children.length > limit && <SidebarSessionLoadMore remainingCount={children.length - limit} onClick={() => setCount(limit + PAGE)} />}
    {!children.length && <NavListAdd label={appCopy.space.newChat} onClick={create} />}
  </NavListGroup>;
}
