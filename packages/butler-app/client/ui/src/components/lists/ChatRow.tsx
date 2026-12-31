import { memo, useEffect, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { useOrganization } from "@/app/space/organization";
import type { SpaceRowData } from "@/app/space/projection";
import { routeActiveChatId } from "@/app/space/routeActive";
import { useSessionUnread } from "@/app/space/unread";
import { useButlerStore } from "@/app/store";
import { NavListRow } from "@/butler-ds";
import { useLongPressAction } from "../layout/useLongPressAction";
import { SpaceDragRow } from "../space/SpaceDragRow";
import { SpaceRowMenu } from "../space/SpaceRowMenu";
import { SubtaskLines } from "../space/SubtaskLine";
import { sessionComputer } from "./sessionComputer";

/** A conversation in a list. `sortable`: rows keep a hand-made order and take drops between them. */
export const ChatRow = memo(function ChatRow({ row, indent, sortable = false }: { row: SpaceRowData; indent?: number; sortable?: boolean }) {
  useAppLocale();
  const active = useButlerStore(s => routeActiveChatId(s) === row.node.entityId);
  const unread = useSessionUnread(row.session);
  const revealed = useOrganization(s => s.revealPath[0] === row.node.key);
  const [menuOpen, setMenuOpen] = useState(false);
  const longPress = useLongPressAction(() => setMenuOpen(true));
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => { if (revealed) ref.current?.scrollIntoView({ block: "nearest" }); }, [revealed]);
  const subtasks = row.session?.subtasks ?? [];
  return <>
    <SpaceDragRow row={row} enabled={sortable}>
      <div ref={ref} {...longPress} onPointerDown={event => { event.stopPropagation(); longPress.onPointerDown(event); }}>
        <NavListRow dataTestClass="tree-row" title={row.title} indent={indent} detail={sessionComputer(row.session)} active={active}
          unread={unread ? appCopy.space.unread : undefined}
          actions={<SpaceRowMenu listed row={row} nested={subtasks.length > 0} at={row.updatedAt} open={menuOpen} onOpenChange={setMenuOpen} />}
          onContextMenu={event => { event.preventDefault(); event.stopPropagation(); setMenuOpen(true); }}
          onClick={() => useButlerStore.getState().openSession(row.node.entityId)} />
      </div>
    </SpaceDragRow>
    <SubtaskLines parentId={row.node.entityId} subtasks={subtasks} />
  </>;
});
