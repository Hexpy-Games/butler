import { useMemo, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { dayKey, listChats, matchesFilter, useLists } from "@/app/lists";
import { projectSpace, type SpaceRowData } from "@/app/space/projection";
import { useMinuteClock } from "@/app/space/minute-clock";
import { useOrganization } from "@/app/space/organization";
import { useButlerStore } from "@/app/store";
import { Box, IconButton, NavListHeading, NavListTitle, PencilLine, Typo } from "@/butler-ds";
import { SidebarSessionLoadMore } from "../layout/SidebarSessionLoadMore";
import { ChatRow } from "./ChatRow";
import { ChatGroups, ChatTree } from "./ChatTree";
import { ListColumn } from "./ListColumn";
import { ListTools } from "./ListTools";

const PAGE = 40;

/** Conversations outside projects, newest first by day. */
export function ChatList() {
  useAppLocale();
  const { filter, grouped } = useLists();
  const copy = appCopy.lists;
  return <ListColumn label={appCopy.space.conversationList} title={<NavListTitle tools={<ListTools sorts>
    <IconButton label={appCopy.space.newChat} onClick={() => useButlerStore.getState().openNewChat()} data-test-class="list-new-chat"><PencilLine size="md" /></IconButton>
  </ListTools>}>{copy.chats}</NavListTitle>}>
    {!grouped ? <ChatDays /> : filter === "all" ? <ChatTree /> : <ChatGroups />}
  </ListColumn>;
}

function ChatDays() {
  useMinuteClock(true);
  const navigation = useButlerStore(s => s.navigation);
  const filter = useLists(s => s.filter);
  const revealed = useOrganization(s => s.revealPath[0]);
  const [count, setCount] = useState(PAGE);
  const chats = useMemo(() => listChats(projectSpace(navigation)).filter(row => matchesFilter(filter, row.pinned, [row.session])), [navigation, filter]);
  const visible = chats.slice(0, Math.max(count, chats.findIndex(row => row.node.key === revealed) + 1));
  const days: Array<{ key: ReturnType<typeof dayKey>; rows: SpaceRowData[] }> = [];
  for (const row of visible) {
    const key = dayKey(row.updatedAt);
    if (days.at(-1)?.key === key) days.at(-1)!.rows.push(row); else days.push({ key, rows: [row] });
  }
  if (!chats.length) return <ListEmpty />;
  return <>
    <nav aria-label={appCopy.space.conversationList}>
      {days.map(day => <section key={day.key}>
        <NavListHeading>{appCopy.lists[day.key]}</NavListHeading>
        {day.rows.map(row => <ChatRow key={row.node.key} row={row} />)}
      </section>)}
    </nav>
    {chats.length > visible.length && <SidebarSessionLoadMore remainingCount={chats.length - visible.length} onClick={() => setCount(n => n + PAGE)} />}
  </>;
}

export function ListEmpty({ children = appCopy.lists.empty }: { children?: string }) {
  return <Box paddingX="xl" paddingY="lg" data-test-class="list-empty"><Typo.Caption as="p" tone="secondary">{children}</Typo.Caption></Box>;
}
