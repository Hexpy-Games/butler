import { appCopy, useAppLocale } from "@/app/copy";
import { listProjects, useLists } from "@/app/lists";
import { projectSpace, type SpaceRowData } from "@/app/space/projection";
import { useButlerStore } from "@/app/store";
import { ArrowLeft, DropdownMenuItem, LayoutDashboard, NavListBar, NavListBarButton, NavListTitle } from "@/butler-ds";
import { CanonSidebarGroups } from "../canon/CanonSidebarGroups";
import { ListColumn } from "./ListColumn";
import { ListTools } from "./ListTools";
import { ProjectChats } from "./ProjectChats";

/** One project: its 과제 by plan, then its conversations. The dashboard is the project itself, so it stands over them. */
export function ProjectContents({ row, floating }: { row: SpaceRowData; floating: boolean }) {
  useAppLocale();
  const id = row.node.entityId;
  const rows = useButlerStore(s => projectSpace(s.navigation));
  const dashboard = useButlerStore(s => s.view.kind === "project-dashboard" && s.view.projectId === id);
  const open = (projectId: string) => {
    useLists.getState().show("projects", projectId);
    if (!floating) useButlerStore.getState().openProjectDashboard(projectId);
  };
  const bar = <NavListBar>
    <NavListBarButton icon={<ArrowLeft />} label={appCopy.lists.allProjects} dataTestClass="project-list-back" onClick={() => useLists.getState().show("projects")} />
    <NavListBarButton icon={<LayoutDashboard />} label={appCopy.lists.dashboard} active={dashboard} dataTestClass="project-dashboard-row"
      onClick={() => useButlerStore.getState().openProjectDashboard(id)} />
  </NavListBar>;
  return <ListColumn label={row.title} bar={bar} title={<NavListTitle menuLabel={`${appCopy.lists.switchProject}: ${row.title}`}
    menu={listProjects(rows).map(project => <DropdownMenuItem key={project.node.key} onSelect={() => open(project.node.entityId)}>{project.title}</DropdownMenuItem>)}
    tools={<ListTools inside />}>{row.title}</NavListTitle>}>
    <CanonSidebarGroups projectId={id} />
    <ProjectChats row={row} />
  </ListColumn>;
}
