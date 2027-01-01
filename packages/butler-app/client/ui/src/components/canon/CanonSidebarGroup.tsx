import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { CanonSidebarGroup as Group, EpicCard } from "@/app/canonApi.ts";
import { epicWaits, useCanonSidebarState } from "@/app/canonSidebarState.ts";
import { useOrganization } from "@/app/space/organization.ts";
import { projectSpace } from "@/app/space/projection.ts";
import { useButlerStore } from "@/app/store.ts";
import { ButtonContainer, Flag, Folder, IconButton, NavAttentionBadge, NavDropTarget, NavListAdd, NavListSection, NavRowSwap, OverflowActionMenu, Plus, Typo, UnreadDot } from "@/butler-ds";
import { useRowMenuGesture } from "../layout/useRowMenuGesture.ts";
import { dueText, type PlanProgress } from "@/app/planProgress.ts";
import { SidebarSessionLoadMore } from "../layout/SidebarSessionLoadMore.tsx";
import { CanonEpicRow } from "./CanonEpicRow.tsx";
import { openPlanOverview } from "./canonNavigation.ts";
import { useCanonSidebarDrag } from "./canonSidebarDrag.ts";

/** Works with no conversation yet, shown at first. */
const PAGE = 20;

/** A plan or the backlog, with the `works` the filter leaves. */
export function CanonSidebarGroup({ projectId, group, plan, works, folds, busy, locked, onCreate, onEdit, onReorder, onMove }: {
  projectId: string; group: Group; plan?: PlanProgress; works: EpicCard[]; folds: boolean; busy: boolean; locked?: string;
  onCreate: () => void; onEdit: () => void; onReorder: (ids: string[]) => void;
  onMove: (epic: EpicCard) => void;
}) {
  const locale = useAppLocale();
  const key = `canon:${projectId}:${group.key}`;
  const expanded = useOrganization(state => state.collapsed.includes(key) === folds);
  const toggle = () => useOrganization.getState().toggle(key);
  const [menuOpen, setMenuOpen] = useState(false), [over, setOver] = useState(false);
  const [limit, setLimit] = useState(PAGE);
  const rowMenu = useRowMenuGesture(() => setMenuOpen(true));
  const source = useCanonSidebarDrag(state => state.source);
  const valid = !locked && source?.projectId === projectId && source.groupKey !== group.key;
  const title = group.kind === "backlog" ? appCopy.canon.backlog : group.title;
  const overview = () => openPlanOverview(projectId, group.kind === "backlog" ? null : group.key);
  const listed = new Set(group.rows.map(epic => epic.id));
  const waiting = works.filter(epic => !listed.has(epic.id));
  const rows = [...works.filter(epic => listed.has(epic.id)), ...waiting.slice(0, limit)];
  const chats = useButlerStore(state => projectSpace(state.navigation));
  const shared = useCanonSidebarState(state => state.sessions);
  const marks = expanded ? [] : works.map(epic => epicWaits(epic, chats, shared));
  const mark = marks.includes("attention") ? "attention" : marks.includes("unread") ? "unread" : undefined;
  const rest = group.kind === "plan" && plan ? [`${plan.done}/${plan.total}`, plan.due && appCopy.canon.due(dueText(plan.due, locale))].filter(Boolean).join(" · ") : String(works.length);
  const restSlot = mark === "attention" ? <NavAttentionBadge>{appCopy.space.attention}</NavAttentionBadge>
    : mark === "unread" ? <UnreadDot label={appCopy.space.unread} />
    : <Typo.Caption as="span" tone="secondary" wrap="nowrap">{rest}</Typo.Caption>;
  const actions = <NavRowSwap open={menuOpen} rest={restSlot}><ButtonContainer size="icon-sm" wrap={false}>
    <IconButton label={locked ?? appCopy.canon.newEpic} aria-label={appCopy.canon.newInGroup(title)} disabled={busy || Boolean(locked)} onClick={onCreate}><Plus /></IconButton>
    <OverflowActionMenu label={appCopy.space.rowMenu(title)} open={menuOpen} onOpenChange={setMenuOpen}
      items={[{ label: appCopy.canon.overview, onSelect: overview }, ...(group.kind === "plan" && !locked ? [{ label: appCopy.canon.edit, onSelect: onEdit }] : []),
        ...(busy || locked ? [] : [{ label: appCopy.canon.newEpic, onSelect: onCreate }])]} />
  </ButtonContainer></NavRowSwap>;
  const reorder = (source: string, target: string, after: boolean) => {
    // Works with no conversation have no personal order: they move between groups, not within one.
    if (!listed.has(source) || !listed.has(target)) return;
    const ids = group.rows.map(row => row.id).filter(id => id !== source);
    ids.splice(ids.indexOf(target) + Number(after), 0, source); onReorder(ids);
  };
  return <>
    <NavDropTarget {...rowMenu} data-canon-group={group.key} drop={valid && over ? "inside" : undefined}
      onDragOver={event => {
        if (!source) return;
        event.stopPropagation();
        if (!valid || busy || (event.target as Element).closest('[data-canon-epic]')) return;
        event.preventDefault(); event.dataTransfer.dropEffect = "move"; setOver(true);
      }} onDragLeave={event => { if (!event.currentTarget.contains(event.relatedTarget as Node)) setOver(false); }}
      onDrop={event => {
        if (!source) return;
        event.preventDefault(); event.stopPropagation();
        if (valid && !busy) onMove(source.epic);
        setOver(false); useCanonSidebarDrag.getState().end();
      }}>
      <NavListSection dataTestClass="canon-sidebar-group" icon={group.kind === "backlog" ? <Folder /> : <Flag />} title={title}
        expanded={expanded} description={mark && appCopy.space[mark]} onToggle={toggle} actions={actions}>
        {rows.map(epic => <CanonEpicRow key={epic.id} projectId={projectId} groupKey={group.key} epic={epic} busy={busy} locked={Boolean(locked)} onDrop={reorder} />)}
        {waiting.length > limit && <SidebarSessionLoadMore remainingCount={waiting.length - limit} onClick={() => setLimit(limit + PAGE)} />}
        {!rows.length && <NavListAdd indent={1} label={appCopy.canon.newEpic} disabled={busy || Boolean(locked)} onClick={onCreate} />}
      </NavListSection>
    </NavDropTarget>
  </>;
}
