import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { useCanonOnlineAvailable } from "@/app/canonOnline";
import { listProjects, matchesFilter, useLists } from "@/app/lists";
import { currentPlan, dueText, usePlanProgress } from "@/app/planProgress";
import { spaceActivity } from "@/app/space/activity";
import { latestInside } from "@/app/space/latest";
import { projectSpace, type SpaceRowData } from "@/app/space/projection";
import { unreadAncestors } from "@/app/space/unread";
import { useButlerStore } from "@/app/store";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger, FolderPlus, IconButton, NavListHeading, NavListRow, NavListTitle } from "@/butler-ds";
import { CanonJoinDialog } from "../canon/CanonJoinDialog";
import { useRowMenuGesture } from "../layout/useRowMenuGesture";
import { SpaceRowMenu } from "../space/SpaceRowMenu";
import { ListEmpty } from "./ChatList";
import { ListColumn } from "./ListColumn";
import { ListTools } from "./ListTools";

/** Every project. `floating`: over the screen, where a press only looks inside the project. */
export function ProjectList({ floating }: { floating: boolean }) {
  useAppLocale();
  const copy = appCopy.lists;
  const filter = useLists(s => s.filter);
  const rows = useButlerStore(s => projectSpace(s.navigation));
  const all = listProjects(rows);
  const shown = all.filter(row => matchesFilter(filter, row.pinned, row.project?.sessions ?? []));
  const pinned = shown.filter(row => row.pinned), rest = shown.filter(row => !row.pinned);
  const list = (items: SpaceRowData[]) => items.map(row => <ProjectRow key={row.node.key} row={row} floating={floating} />);
  return <ListColumn label={copy.projects} title={<NavListTitle tools={<ListTools><NewProject /></ListTools>}>{copy.projects}</NavListTitle>}>
    <nav aria-label={copy.projects}>
      {pinned.length > 0 && <NavListHeading>{copy.pinned}</NavListHeading>}
      {list(pinned)}
      {pinned.length > 0 && rest.length > 0 && <NavListHeading>{copy.recent}</NavListHeading>}
      {list(rest)}
      {shown.length === 0 && <ListEmpty>{all.length ? copy.empty : copy.noProjects}</ListEmpty>}
    </nav>
  </ListColumn>;
}

function ProjectRow({ row, floating }: { row: SpaceRowData; floating: boolean }) {
  const locale = useAppLocale();
  const id = row.node.entityId;
  const plan = currentPlan(usePlanProgress(id));
  const latest = useButlerStore(s => latestInside(projectSpace(s.navigation)).get(row.node.key));
  const unread = useButlerStore(s => unreadAncestors(projectSpace(s.navigation)).has(row.node.key));
  const active = useButlerStore(s => s.view.kind === "project-dashboard" && s.view.projectId === id);
  const [menuOpen, setMenuOpen] = useState(false);
  const rowMenu = useRowMenuGesture(() => setMenuOpen(true));
  const sessions = row.project?.sessions ?? [];
  const states = sessions.map(session => spaceActivity(session));
  const detail = plan ? [appCopy.lists.plan(plan.title, plan.done, plan.total), plan.due && appCopy.canon.due(dueText(plan.due, locale))].filter(Boolean).join(" · ")
    : sessions.length ? appCopy.lists.chatCount(sessions.length) : undefined;
  return <div {...rowMenu}><NavListRow dataTestClass="project-row" title={row.title} detail={detail} active={active} unread={unread ? appCopy.space.unread : undefined}
    actions={<SpaceRowMenu listed row={row} attention={sessions.some(session => session.attention_required)} running={states.includes("working")} at={latest}
      open={menuOpen} onOpenChange={setMenuOpen} />}
    onClick={() => {
      useLists.getState().show("projects", id);
      if (!floating) useButlerStore.getState().openProjectDashboard(id);
    }} /></div>;
}

function NewProject() {
  const online = useCanonOnlineAvailable();
  const [joinOpen, setJoinOpen] = useState(false);
  const create = () => useButlerStore.getState().setProjectCreateDialogOpen(true);
  const icon = <FolderPlus size="md" />;
  if (!online) return <IconButton label={appCopy.space.newProject} onClick={create}>{icon}</IconButton>;
  return <>
    <DropdownMenu>
      <DropdownMenuTrigger asChild><IconButton label={appCopy.space.newProject}>{icon}</IconButton></DropdownMenuTrigger>
      <DropdownMenuContent align="end" sideOffset={6}>
        <DropdownMenuItem onSelect={create}>{appCopy.space.newProject}</DropdownMenuItem>
        <DropdownMenuItem onSelect={() => setJoinOpen(true)}>{appCopy.canon.online.join}</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
    {joinOpen && <CanonJoinDialog onOpenChange={setJoinOpen} />}
  </>;
}
