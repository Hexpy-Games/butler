import { CanonBoundChats } from "./CanonBoundChats.tsx";
import { spaceActivity } from "@/app/space/activity.ts";
import { useState } from "react";
import { NavDropTarget, NavListRow, NavListStatus } from "@/butler-ds";
import { carriesSessionState, useCanonSidebarState } from "@/app/canonSidebarState.ts";
import { useButlerStore } from "@/app/store.ts";
import { projectSpace } from "@/app/space/projection.ts";
import { useSessionUnread } from "@/app/space/unread.ts";
import { appCopy } from "@/app/copy.ts";
import type { EpicCard } from "@/app/canonApi.ts";
import { useLongPressAction } from "../layout/useLongPressAction.ts";
import { epicTime } from "@/app/canonEpicTime.ts";
import { CanonEpicMenu } from "./CanonEpicMenu.tsx";
import { SpaceRowMenu } from "../space/SpaceRowMenu.tsx";
import { CanonAvatar } from "./CanonAvatar.tsx";
import { LOCAL_PERSON_ID } from "./localPerson.ts";
import { openEpicConversation } from "./canonNavigation.ts";
import { CANON_EPIC_MIME, useCanonSidebarDrag } from "./canonSidebarDrag.ts";

export function CanonEpicRow({ projectId, groupKey, epic, busy, locked, onDrop }: {
  projectId: string; groupKey: string; epic: EpicCard; busy: boolean; locked: boolean;
  onDrop: (sourceId: string, targetId: string, after: boolean) => void;
}) {
  const row = useButlerStore(state => epic.home_session_id ? projectSpace(state.navigation).get(`s:${epic.home_session_id}`) : undefined);
  const at = useButlerStore(state => epicTime(epic, projectSpace(state.navigation)));
  const active = useButlerStore(state => state.activeChatId === epic.home_session_id && state.view.kind === "session");
  const carries = useCanonSidebarState(state => carriesSessionState(state.sessions[epic.home_session_id ?? ""], epic.id));
  const session = carries ? row?.session : undefined;
  const unread = useSessionUnread(session);
  const held = epic.queue?.state === "running" && epic.queue.hold;
  const running = spaceActivity(session) === "working";
  const person = epic.agent?.person ?? epic.assignee;
  const [menuOpen, setMenuOpen] = useState(false);
  const longPress = useLongPressAction(() => { setMenuOpen(true); });
  const [drop, setDrop] = useState<"before" | "after">();
  const source = useCanonSidebarDrag(state => state.source);
  const valid = source?.projectId === projectId && source.groupKey === groupKey && source.epic.id !== epic.id;
  return <><NavDropTarget {...longPress} onPointerDown={event => { event.stopPropagation(); longPress.onPointerDown(event); }} data-canon-epic={epic.id} drop={valid ? drop : undefined}
    dragging={source?.epic.id === epic.id} draggable={!busy}
    onDragStart={event => {
      event.stopPropagation(); event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData(CANON_EPIC_MIME, epic.id);
      useCanonSidebarDrag.getState().start(projectId, groupKey, epic);
    }} onDragEnd={() => { setDrop(undefined); useCanonSidebarDrag.getState().end(); }}
    onDragOver={event => {
      if (!source) return;
      event.stopPropagation();
      if (!valid || busy) { event.dataTransfer.dropEffect = "none"; return; }
      event.preventDefault(); event.dataTransfer.dropEffect = "move";
      const box = event.currentTarget.getBoundingClientRect();
      setDrop(event.clientY > box.top + box.height / 2 ? "after" : "before");
    }} onDragLeave={event => { if (!event.currentTarget.contains(event.relatedTarget as Node)) setDrop(undefined); }}
    onDrop={event => {
      if (!source) return;
      event.preventDefault(); event.stopPropagation();
      if (valid && !busy) onDrop(source.epic.id, epic.id, drop === "after");
      setDrop(undefined); useCanonSidebarDrag.getState().end();
    }}>
    <NavListRow indent={1} dataTestClass="canon-epic-row" active={active} title={epic.title} mark={<NavListStatus status={epic.canon_status} />}
      description={appCopy.canon.statuses[epic.canon_status]} unread={unread ? appCopy.space.unread : undefined}
      adornment={(epic.agent || person !== LOCAL_PERSON_ID) && <CanonAvatar agent={epic.agent} person={epic.assignee} />}
      actions={row ? <SpaceRowMenu listed row={row} running={running} attention={held} quiet={!carries} at={at} open={menuOpen} onOpenChange={setMenuOpen} />
        : <CanonEpicMenu projectId={projectId} epic={epic} locked={locked} running={running} attention={held} at={at} open={menuOpen} onOpenChange={setMenuOpen} />}
      onContextMenu={event => { event.preventDefault(); event.stopPropagation(); setMenuOpen(true); }}
      onClick={() => void openEpicConversation(projectId, epic)} />
  </NavDropTarget><CanonBoundChats epic={epic} /></>;
}
