import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { useOrganization } from "@/app/space/organization";
import { projectSpace, type SpaceRowData } from "@/app/space/projection";
import { unreadAncestors } from "@/app/space/unread";
import { latestInside } from "@/app/space/latest";
import { ButtonContainer, IconButton, LayoutDashboard, NavRowSwap, UnreadDot } from "@/butler-ds";
import { SpaceRowMenu } from "./SpaceRowMenu";
import { SpaceRowTime } from "./SpaceRowTime";

/**
 * The project page and the row menu show on hover; the chevron sits by the
 * title. At rest the row shows when it last changed, or the unread dot while
 * it is folded over an unread chat.
 */
export function SpaceRowActions({ row, collapsible, menuOpen, onMenuChange, nested = false, timed = true }: {
  row: SpaceRowData;
  collapsible: boolean;
  menuOpen: boolean;
  onMenuChange(open: boolean): void;
  /** The row shows its unfinished subtasks beneath it. */
  nested?: boolean;
  /** False where the row already prints its time (the flat lists). */
  timed?: boolean;
}) {
  useAppLocale();
  const expanded = useOrganization(s => !s.collapsed.includes(row.node.key));
  const unreadInside = useButlerStore(s => unreadAncestors(projectSpace(s.navigation)).has(row.node.key));
  const latest = useButlerStore(s => latestInside(projectSpace(s.navigation)).get(row.node.key));
  const showDot = !expanded && unreadInside;
  // The dot keeps the rest slot until its exit fade ends.
  const [dotMounted, setDotMounted] = useState(showDot);
  if (showDot && !dotMounted) setDotMounted(true);
  const menu = <SpaceRowMenu row={row} nested={nested} at={timed && row.node.kind === "session" ? row.updatedAt : undefined} open={menuOpen} onOpenChange={onMenuChange} />;
  if (row.node.kind === "session") return menu;
  const buttons = (
    <ButtonContainer size="icon-sm" wrap={false}
      onPointerDown={e => e.stopPropagation()}
      onClick={e => e.stopPropagation()}>
      {row.node.kind === "project" && (
        <IconButton
          label={`${row.title} ${appCopy.space.dashboard}`}
          onClick={() => useButlerStore.getState().openProjectDashboard(row.node.entityId)}>
          <LayoutDashboard />
        </IconButton>
      )}
      {menu}
    </ButtonContainer>
  );
  return <NavRowSwap open={menuOpen} rest={collapsible && dotMounted
    ? <UnreadDot label={appCopy.space.unread} present={showDot} onExitComplete={() => setDotMounted(false)} />
    : timed && latest && <SpaceRowTime at={latest} />}>{buttons}</NavRowSwap>;
}
