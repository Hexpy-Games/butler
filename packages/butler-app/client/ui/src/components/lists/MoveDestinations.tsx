import { useEffect, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { listProjects } from "@/app/lists";
import { useSpaceDrag } from "@/app/space/drag";
import { requestSpaceMove } from "@/app/space/move";
import { projectSpace } from "@/app/space/projection";
import { useButlerStore } from "@/app/store";
import { Briefcase, GeneralChat, NavDropPanel, NavDropPanelItem } from "@/butler-ds";

/** While a conversation is dragged: the places outside this list it can move to. */
export function MoveDestinations() {
  useAppLocale();
  const key = useSpaceDrag(s => s.source);
  const rows = useButlerStore(s => projectSpace(s.navigation));
  const [at, setAt] = useState<{ anchor: Element; y: number } | null>(null);
  const source = key ? rows.get(key) : undefined;
  const chat = source?.session ? source : undefined;
  useEffect(() => {
    if (!chat) { setAt(null); return; }
    // Opens on the drag's first movement: changing the page inside dragstart can end the drag.
    const place = (event: DragEvent) => {
      const anchor = document.querySelector('[data-test-class="app-sidebar"]');
      if (anchor) setAt({ anchor, y: event.clientY });
    };
    document.addEventListener("dragover", place, { capture: true, once: true });
    return () => document.removeEventListener("dragover", place, true);
  }, [chat?.node.key]);
  if (!chat || !at) return null;
  const from = chat.node.scopeProjectId;
  const move = (target: string | null) => {
    requestSpaceMove(rows, chat.node.key, target, "inside");
    useSpaceDrag.getState().end();
  };
  const projects = listProjects(rows).filter(project => project.node.entityId !== from);
  if (!from && !projects.length) return null;
  return <NavDropPanel title={appCopy.space.moveDestination} anchor={at.anchor} pointerY={at.y}>
    {from && <NavDropPanelItem icon={<GeneralChat />} label={appCopy.lists.chats} onDrop={() => move(null)} />}
    {projects.map(project => <NavDropPanelItem key={project.node.key} icon={<Briefcase />} label={project.title} onDrop={() => move(project.node.key)} />)}
  </NavDropPanel>;
}
