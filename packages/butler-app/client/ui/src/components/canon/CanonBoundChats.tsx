import { useState } from "react";
import { NavListRow, Stack } from "@/butler-ds";
import { useButlerStore } from "@/app/store.ts";
import { projectSpace, type SpaceRowData } from "@/app/space/projection.ts";
import { useSessionUnread } from "@/app/space/unread.ts";
import { appCopy } from "@/app/copy.ts";
import type { EpicCard } from "@/app/canonApi.ts";
import { nestsUnder } from "@/app/canonSidebarState.ts";
import { useRowMenuGesture } from "../layout/useRowMenuGesture.ts";
import { SpaceRowMenu } from "../space/SpaceRowMenu.tsx";
function BoundChatRow({ row }: { row: SpaceRowData }) {
  const active = useButlerStore(state => state.activeChatId === row.node.entityId);
  const unread = useSessionUnread(row.session);
  const [menuOpen, setMenuOpen] = useState(false);
  const rowMenu = useRowMenuGesture(() => setMenuOpen(true));
  return <div {...rowMenu}><NavListRow indent={1} mark={<></>} title={row.title} active={active}
    unread={unread ? appCopy.space.unread : undefined}
    actions={<SpaceRowMenu listed row={row} at={row.updatedAt} open={menuOpen} onOpenChange={setMenuOpen} />}
    onClick={() => void useButlerStore.getState().openSession(row.node.entityId)} /></div>;
}
export function CanonBoundChats({ epic }: { epic: EpicCard }) {
  const navigation = useButlerStore(state => state.navigation);
  const rows = projectSpace(navigation);
  const bound = epic.sessions.filter(s => nestsUnder(epic, s)).flatMap(({ session_id: id }) => {
    const row = rows.get(`s:${id}`); return row ? [row] : [];
  });
  if (!bound.length) return null;
  return <Stack gap="none" data-test-class="canon-bound-chats">{bound.map(row => <BoundChatRow key={row.node.entityId} row={row} />)}</Stack>;
}
