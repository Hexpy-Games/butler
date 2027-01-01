import { useEffect, useRef } from "react";
import { useAppLocale } from "@/app/copy";
import { useLists } from "@/app/lists";
import { useOrganization } from "@/app/space/organization";
import { projectSpace } from "@/app/space/projection";
import { useButlerStore } from "@/app/store";
import { SidebarStage } from "@/butler-ds";
import { SpaceDialogs } from "../space/SpaceDialogs";
import { ChatList } from "./ChatList";
import { MoveDestinations } from "./MoveDestinations";
import { ProjectContents } from "./ProjectContents";
import { ProjectList } from "./ProjectList";

/** The one list beside the rail. `floating`: it is over the screen, not beside it. */
export function ListSidebar({ floating = false }: { floating?: boolean }) {
  useAppLocale();
  const { section, projectId } = useLists();
  const navigation = useButlerStore(s => s.navigation);
  const activeChatId = useButlerStore(s => s.activeChatId);
  const rows = projectSpace(navigation);
  const previous = useRef(navigation.space.nodes);
  useEffect(() => {
    // A chat that just appeared or moved is brought into view.
    const active = navigation.space.nodes.find(node => node.entityId === activeChatId);
    const before = previous.current.find(node => node.entityId === activeChatId);
    if (active && (!before || active.parentKey !== before.parentKey)) useOrganization.getState().reveal(active.key, false);
    previous.current = navigation.space.nodes;
  }, [activeChatId, navigation.space.nodes]);
  const project = projectId ? rows.get(`p:${projectId}`) ?? [...rows.values()].find(row => row.project?.id === projectId) : undefined;
  return <>
    <SidebarStage path={section === "projects" && project ? [section, project.node.key] : [section]}>
      {section === "chats" ? <ChatList /> : project
        ? <ProjectContents row={project} floating={floating} /> : <ProjectList floating={floating} />}
    </SidebarStage>
    <MoveDestinations />
    <SpaceDialogs rows={rows} />
  </>;
}
