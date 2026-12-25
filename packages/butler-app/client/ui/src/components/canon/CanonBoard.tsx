import { apiErrorCode } from "@/app/api.ts";
import { useCanonOnlineLink, useCanonOnlineLock } from "@/app/canonOnline.ts";
import { CanonOnlineDialog } from "./CanonOnlineDialog.tsx";
import { CanonOnlineStatusButton } from "./CanonOnlineStatusButton.tsx";
import { CanonTagChooser } from "./CanonTagChooser.tsx";
import { useCanonTagEditor } from "./useCanonTagEditor.tsx";
import { CanonBoardPlanSelect } from "./CanonBoardPlanSelect.tsx";
import { CanonBoardSearch } from "./CanonBoardSearch.tsx";
import { useCanonPlanSelection } from "./useCanonPlanSelection.ts";
import { useEffect, useMemo, useRef, useState } from "react";
import { canonEpicPlan } from "./canonPlanSelection.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { CanonPlan } from "@/app/canonApi.ts";
import { Box, Button, ButtonContainer, Grid, KanbanDragScope, Plus, Stack, Tooltip, Typo } from "@/butler-ds";
import { useButlerStore } from "@/app/store.ts";
import { canComplete, canonCards } from "./canonLanes.ts";
import { useCanonBoard } from "./useCanonBoard.ts";
import { CanonPlanLanes } from "./CanonPlanLanes.tsx";
import { EpicCreateDialog } from "./EpicCreateDialog.tsx";
import { PlanFormDialog } from "./PlanFormDialog.tsx";
import { useCanonSelection } from "./useCanonSelection.ts";

export function CanonBoard({ projectId, bottomInset }: { projectId: string; bottomInset?: number; onOpenSession: (id: string) => void }) {
  const locale = useAppLocale();
  const disconnected = useButlerStore(state => state.liveConnectionLost);
  const board = useCanonBoard(projectId);
  const link = useCanonOnlineLink(projectId, { poll: true });
  const locked = useCanonOnlineLock(projectId);
  const [onlineOpen, setOnlineOpen] = useState(false);
  const selectionDetail = useCanonSelection(projectId);
  const [create, setCreate] = useState<{ planId: string | null } | null>(null);
  const [planForm, setPlanForm] = useState<{ plan?: CanonPlan } | null>(null);
  // The filter manages tags like the 과제 picker; creating a tag leaves the filter as it is.
  const tagEditor = useCanonTagEditor(projectId), tags = tagEditor.tags;
  const [filterState, setFilterState] = useState<{ projectId: string; ids: string[] }>({ projectId, ids: [] });
  // A deleted tag drops out of the filter instead of leaving the board empty.
  const tagFilter = (filterState.projectId === projectId ? filterState.ids : []).filter(id => tags.some(tag => tag.id === id));
  const setTagFilter = (ids: string[]) => setFilterState({ projectId, ids });
  const matches = (epic: { tags: { id: string }[] }) => !tagFilter.length || epic.tags.some(tag => tagFilter.includes(tag.id));
  const copy = appCopy.canon;
  const canon = board.canon?.project_id === projectId ? board.canon : null;
  const selection = useCanonPlanSelection(projectId, canon);
  const cards = useMemo(() => new Map(canon ? canonCards(canon).map(card => [card.id, card]) : []), [canon]);
  const show = (id: string) => {
    const plan = canon ? canonEpicPlan(canon, id) : undefined;
    if (plan !== undefined && plan !== selection.id) selection.select(plan);
    const card = cards.get(id);
    if (card && !matches(card)) setTagFilter([]);
  };
  // Counts repeated choices of the open task, so its card scrolls into view again.
  const [reveal, setReveal] = useState(0);
  // A newly selected task brings its plan on screen, so a task opened from chat is seen in its lanes; a tag filter that would hide the task is cleared.
  const shownFor = useRef<string | null>(null);
  useEffect(() => {
    const epic = selectionDetail.selected;
    if (!epic) { shownFor.current = null; return; }
    if (!canon || !cards.has(epic) || shownFor.current === epic) return;
    shownFor.current = epic;
    show(epic);
  }, [canon, selectionDetail.selected, cards, show]);
  const selectedPlan = canon?.plans.find(plan => plan.id === selection.id);
  return <><Stack gap="lg" data-test-class="canon-board">
    {disconnected && <Typo.Caption role="status">{appCopy.projectSignpost.disconnected}</Typo.Caption>}
    <Stack align="row" cross="center" justify="between" gap="sm" wrap>
    <Stack align="row" cross="center" gap="sm" minWidth="0" shrink wrap><Box minWidth="0" shrink><CanonBoardPlanSelect plans={canon?.plans ?? []} value={selection.id} bottomInset={bottomInset} onChange={id => { selection.select(id); selectionDetail.select(null); }} /></Box>
      <Box minWidth="0" shrink><CanonTagChooser filter tags={tags} value={tagFilter} onChange={setTagFilter} disabled={tagEditor.busy} onCreate={locked ? undefined : tagEditor.onCreate} onManage={locked ? undefined : tagEditor.onManage} /></Box>
      <CanonBoardSearch canon={canon} bottomInset={bottomInset} onSelect={id => { if (id === selectionDetail.selected) { show(id); setReveal(reveal => reveal + 1); } else selectionDetail.select(id); }} /></Stack>
    <ButtonContainer size="sm" justify="end">
      {link && <CanonOnlineStatusButton link={link} onOpen={() => setOnlineOpen(true)} />}
      <Tooltip label={locked}><Button size="sm" variant="outline" disabled={Boolean(locked)} onClick={() => setCreate({ planId: selection.id })}><Plus size="sm" />{copy.newEpic}</Button></Tooltip>
      <Tooltip label={locked}><Button size="sm" disabled={Boolean(locked)} onClick={() => setPlanForm({})}><Plus size="sm" />{copy.newPlan}</Button></Tooltip>
    </ButtonContainer>
    </Stack>
    {Boolean(board.error) && <Stack align="row" cross="center"><Typo.Caption role="status">{apiErrorCode(board.error) === "butler_account_signed_out" ? copy.online.signInNeeded : appCopy.feedback.dashboardRetry}</Typo.Caption>
      <Button size="sm" variant="ghost" onClick={() => void board.refresh()}>{appCopy.feedback.retry}</Button></Stack>}
    {!canon && !board.error && <Typo.Caption role="status">{appCopy.feedback.dashboardLoading}</Typo.Caption>}
    {canon && <Grid columns="1" cross="start" gap="lg">
      <KanbanDragScope onMove={move => void board.move(move)} disabled={board.busy || board.moving || Boolean(locked)}
        canDrop={(id, lane) => canComplete(cards.get(id), lane)} labels={copy.drag}>
      <Stack gap="xl">
        {!selectedPlan && <Box data-canon-backlog><CanonPlanLanes plan={{ id: null, title: copy.backlog, works: canon.backlog }}
          caption={planCaption({ works: canon.backlog, due_on: null }, locale)} matches={matches} selected={selectionDetail.selected}
          onSelect={selectionDetail.select} locked={locked} bottomInset={bottomInset} reveal={reveal} onCreate={planId => setCreate({ planId })} /></Box>}
        {selectedPlan && <CanonPlanLanes key={selectedPlan.id} plan={selectedPlan} caption={planCaption(selectedPlan, locale)}
          matches={matches} selected={selectionDetail.selected} onSelect={selectionDetail.select} onCreate={planId => setCreate({ planId })}
          locked={locked} bottomInset={bottomInset} reveal={reveal} onEdit={() => setPlanForm({ plan: selectedPlan })} />}
      </Stack>
      </KanbanDragScope>
    </Grid>}
    {create && <EpicCreateDialog projectId={projectId} plans={canon?.plans ?? []} defaultPlanId={create.planId} onClose={() => setCreate(null)}
      onRefresh={board.refresh} onCreated={epic => { selectionDetail.select(epic.id); }} />}
    {planForm && <PlanFormDialog projectId={projectId} plan={planForm.plan} onCreated={id => { selection.select(id); selectionDetail.select(null); }} onClose={() => setPlanForm(null)} onRefresh={board.refresh} />}
    {tagEditor.dialog}
  </Stack>
    {onlineOpen && <CanonOnlineDialog key={projectId} projectId={projectId} open={onlineOpen} onOpenChange={setOnlineOpen} />}
  </>;
}
function planCaption(plan: { works: Array<{ canon_status: string }>; due_on: string | null }, locale: string): string {
  const progress = appCopy.canon.done(plan.works.filter(epic => epic.canon_status === "done").length, plan.works.length);
  if (!plan.due_on) return progress;
  const date = new Intl.DateTimeFormat(locale, { month: "long", day: "numeric", timeZone: "UTC" }).format(new Date(`${plan.due_on}T00:00:00Z`));
  return `${progress} · ${appCopy.canon.due(date)}`;
}
