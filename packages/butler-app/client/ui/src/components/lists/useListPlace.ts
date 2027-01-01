import { useEffect } from "react";
import { chatScope, placeProject, placeSection, useLists, type ListSection } from "@/app/lists";
import { projectSpace } from "@/app/space/projection";
import { useButlerStore } from "@/app/store";

/** A list that floated away gives way to the screen's own list. */
export function useListReturn(floating: boolean) {
  useEffect(() => {
    if (floating) return;
    const { view, activeChatId, navigation } = useButlerStore.getState();
    const place = { view, activeChatId }, scope = chatScope(projectSpace(navigation), activeChatId);
    const section = placeSection(place, scope), lists = useLists.getState();
    if (section && lists.section !== section) lists.show(section, placeProject(place, scope));
  }, [floating]);
}

/** The list follows the screen: opening an item anywhere shows the list it belongs to. */
export function useListPlace(): ListSection | null {
  const view = useButlerStore(s => s.view);
  const activeChatId = useButlerStore(s => s.activeChatId);
  const scope = useButlerStore(s => chatScope(projectSpace(s.navigation), s.activeChatId));
  const place = { view, activeChatId };
  const section = placeSection(place, scope), projectId = placeProject(place, scope);
  const viewKey = view.kind === "session" ? activeChatId : JSON.stringify(view);
  useEffect(() => {
    if (!section) return;
    const lists = useLists.getState();
    if (lists.section !== section || lists.projectId !== projectId) lists.show(section, projectId);
    useLists.setState(state => ({ last: { ...state.last, [section]: view.kind === "session" ? { chatId: activeChatId } : { view } } }));
  }, [section, projectId, viewKey]);
  return section;
}
