import { useState } from "react";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger, IconButton, NavListGroup, Plus } from "@/butler-ds";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { getCanon, getCanonPlan, type CanonPlan, type CanonSidebarGroup as Group, type EpicCard } from "@/app/canonApi.ts";
import { useCanonOnlineLock } from "@/app/canonOnline.ts";
import { epicWaits, useCanonSidebarState } from "@/app/canonSidebarState.ts";
import { matchesFilter, useLists } from "@/app/lists.ts";
import { projectSpace } from "@/app/space/projection.ts";
import { useButlerStore } from "@/app/store.ts";
import { planFinished, usePlanProgress, workFinished, type PlanProgress } from "@/app/planProgress.ts";
import { notifyError } from "@/app/notifications.ts";
import { ListEmpty } from "../lists/ChatList.tsx";
import { CanonSidebarGroup } from "./CanonSidebarGroup.tsx";
import { useCanonSidebar } from "./useCanonSidebar.ts";
import { EpicCreateDialog } from "./EpicCreateDialog.tsx";
import { PlanFormDialog } from "./PlanFormDialog.tsx";
import { openEpicConversation } from "./canonNavigation.ts";

type Dialog = { kind: "create"; planId: string | null; plans: CanonPlan[] } | { kind: "plan"; plan?: CanonPlan };
type Shown = { group: Group; plan?: PlanProgress; finished: boolean; works: EpicCard[] };
/** The plans the filter leaves, including finished work that is on screen or waits when filtering for open work. */
function useShownGroups(projectId: string, groups: Group[]): Shown[] {
  const plans = usePlanProgress(projectId);
  const filter = useLists(state => state.inside);
  const active = useButlerStore(state => state.view.kind === "session" ? state.activeChatId : null);
  const chats = projectSpace(useButlerStore(state => state.navigation));
  const shared = useCanonSidebarState(state => state.sessions);
  if (!plans) return [];
  const open = (epic: EpicCard) => Boolean(active) && epic.home_session_id === active;
  const kept = (epic: EpicCard) => open(epic) || epicWaits(epic, chats, shared);
  const matches = (epic: EpicCard) => {
    if (filter === "open" || filter === "done") return workFinished(epic) === (filter === "done") || (filter === "open" && kept(epic));
    const chat = chats.get(`s:${epic.home_session_id}`);
    return matchesFilter(filter, chat?.pinned ?? false, [chat?.session]);
  };
  const shown = groups.map((group): Shown => {
    const plan = plans.find(plan => plan.id === group.key);
    const listed = new Set(group.rows.map(epic => epic.id));
    return { group, plan, finished: Boolean(plan && planFinished(plan)),
      works: [...group.rows, ...plan?.works.filter(epic => !listed.has(epic.id)) ?? []].filter(matches) };
  }).filter(({ finished, works }) => works.length > 0 && (filter !== "open" || !finished || works.some(kept)) || !finished && (filter === "open" || filter === "all"));
  // Under way first, the nearest due at the top; then the backlog; then the past, latest first.
  const place = ({ group, finished }: Shown) => finished ? 2 : Number(group.kind === "backlog");
  return shown.sort((a, b) => place(a) - place(b)
    || (a.plan?.due ?? "9999").localeCompare(b.plan?.due ?? "9999") * (a.finished ? -1 : 1));
}
/** A project's plans and its backlog. Empty ones keep their creation action. */
export function CanonSidebarGroups({ projectId }: { projectId: string }) {
  useAppLocale();
  const state = useCanonSidebar(projectId, true);
  const locked = useCanonOnlineLock(projectId);
  const planned = Boolean(state.sidebar?.groups.some(group => group.kind === "plan"));
  const groups = useShownGroups(projectId, state.sidebar?.groups ?? []);
  const filtered = useLists(state => state.inside !== "open");
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const create = async (planId: string | null) => {
    try { setDialog({ kind: "create", planId, plans: (await getCanon(projectId)).plans }); }
    catch (error) { notifyError(error, appCopy.interfaceFeedback.requestFailed); }
  };
  const edit = async (planId: string) => {
    try { setDialog({ kind: "plan", plan: await getCanonPlan(planId) }); }
    catch (error) { notifyError(error, appCopy.interfaceFeedback.requestFailed); }
  };
  const add = <DropdownMenu>
    <DropdownMenuTrigger asChild><IconButton disabled={Boolean(locked)} label={locked ?? appCopy.lists.add} data-test-class="project-add"><Plus /></IconButton></DropdownMenuTrigger>
    <DropdownMenuContent align="end" sideOffset={6}>
      <DropdownMenuItem onSelect={() => setDialog({ kind: "plan" })}>{appCopy.canon.newPlan}</DropdownMenuItem>
      <DropdownMenuItem onSelect={() => void create(null)}>{appCopy.canon.newEpic}</DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>;
  return <NavListGroup title={appCopy.lists.plans} actions={add}>
    {groups.map(({ group, plan, finished, works }) => <CanonSidebarGroup key={group.key} projectId={projectId} group={group} plan={plan} works={works} folds={finished || (planned && group.kind === "backlog")} busy={state.busy} locked={locked}
      onCreate={() => void create(group.kind === "backlog" ? null : group.key)} onEdit={() => void edit(group.key)}
      onReorder={ids => void state.reorder(group.key, ids)} onMove={epic => void state.move(epic, group.key, group.kind === "backlog" ? appCopy.canon.backlog : group.title)} />)}
    {filtered && !groups.length && <ListEmpty />}
    {dialog?.kind === "create" && <EpicCreateDialog projectId={projectId} plans={dialog.plans} defaultPlanId={dialog.planId}
      onClose={() => setDialog(null)} onRefresh={state.refresh} onCreated={epic => void openEpicConversation(projectId, epic)} />}
    {dialog?.kind === "plan" && <PlanFormDialog projectId={projectId} plan={dialog.plan} onClose={() => setDialog(null)} onRefresh={state.refresh} />}
  </NavListGroup>;
}
