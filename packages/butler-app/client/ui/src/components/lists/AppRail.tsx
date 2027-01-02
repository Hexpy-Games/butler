import { useShallow } from "zustand/react/shallow";
import { appCopy, useAppLocale } from "@/app/copy";
import { useLists, type ListSection } from "@/app/lists";
import { sessionWaits, useSessionUnread } from "@/app/space/unread";
import { useButlerStore } from "@/app/store";
import type { SessionSummary } from "@/app/types";
import { Box, Briefcase, Clock3, GeneralChat, Globe2, Library, NavDropTarget, NavRail, NavRailItem, NavRailMark, Settings } from "@/butler-ds";
import { openBrowser, useBrowserState } from "../browser/browserBridge";
import { useElementDrag } from "../browser/elementDrag";
import { beginDwell } from "../library/libraryDrop";
import { RailUpdateItem } from "./RailUpdateItem";

/** What waits in these conversations; one that needs the user outranks a new reply. */
function waiting(sessions: SessionSummary[]): "attention" | "unread" | undefined {
  let waits: ReturnType<typeof sessionWaits>;
  for (const session of sessions) {
    if (session.archived) continue;
    const state = sessionWaits(session);
    if (state === "attention") return state;
    if (state) waits = state;
  }
  return waits;
}

/** The app's places. `listed`: which list is on screen; null while the screen stands alone. */
export function AppRail({ listed, onSection, onRest, onLeave }: { listed: ListSection | null; onSection: (section: ListSection) => void;
  /** Given while the list is folded: the pointer rests on its icon. */
  onRest?: (section: ListSection) => void; onLeave: () => void }) {
  useAppLocale();
  const copy = appCopy.lists;
  const kind = useButlerStore(s => s.view.kind);
  const chatId = useButlerStore(s => s.activeChatId);
  const general = useButlerStore(s => s.navigation.chats.find(chat => chat.id === "general"));
  const generalUnread = useSessionUnread(general);
  const news = useButlerStore(useShallow(s => ({
    chats: waiting(s.navigation.chats.filter(chat => chat.id !== "general" && !chat.project_id)),
    projects: waiting(s.navigation.projects.flatMap(project => project.archived ? [] : project.sessions ?? [])),
  })));
  const notice = (kind: ReturnType<typeof waiting>) => kind && appCopy.space[kind];
  const go = (open: () => void) => () => { open(); onLeave(); };
  const store = useButlerStore.getState;
  return <NavRail ariaLabel={copy.places} footer={<>
    <RailUpdateItem />
    <NavRailItem label={appCopy.sidebar.settings} icon={<Settings />} onClick={() => store().openSettings("general")} />
  </>}>
    <NavRailItem label={copy.butler} icon={<NavRailMark />} dataTestClass="rail-butler"
      active={!listed && kind === "session" && chatId === "general"} notice={notice(general?.attention_required ? "attention" : generalUnread ? "unread" : undefined)} onClick={go(() => store().openSession("general"))} />
    <NavRailItem label={copy.chats} icon={<GeneralChat />} tone="indigo" dataTestClass="rail-chats" active={listed === "chats"} notice={notice(news.chats)}
      onClick={() => onSection("chats")} onRest={onRest && (() => onRest("chats"))} />
    <NavRailItem label={copy.projects} icon={<Briefcase />} tone="lavender" dataTestClass="rail-projects" active={listed === "projects"} notice={notice(news.projects)}
      onClick={() => onSection("projects")} onRest={onRest && (() => onRest("projects"))} />
    <NavRailItem label={appCopy.space.automations} icon={<Clock3 />} tone="green" dataTestClass="rail-schedules" active={!listed && (kind === "automations" || kind === "automation-detail")}
      onClick={go(() => void store().setView({ kind: "automations" }))} />
    <RailBrowser active={!listed && (kind === "browser" || kind === "history")} onLeave={onLeave} />
    <RailLibrary active={!listed && kind === "library"} onClick={go(() => void store().setView({ kind: "library" }))} />
  </NavRail>;
}

function RailBrowser({ active, onLeave }: { active: boolean; onLeave: () => void }) {
  const enabled = useBrowserState(s => s.enabled);
  if (!window.butlerBrowser) return null;
  return <NavRailItem label={enabled ? appCopy.browser.title : appCopy.browser.updateRequired} icon={<Globe2 />} tone="sky" active={active} disabled={!enabled}
    dataTestClass="browser-entry" onClick={() => { void openBrowser(); onLeave(); }} />;
}

/** Also where answers and page elements are dropped to be saved. */
function RailLibrary({ active, onClick }: { active: boolean; onClick: () => void }) {
  const dropping = useElementDrag(s => s.target?.kind === "library");
  return <Box data-flight-target="library"><NavDropTarget onDwell={beginDwell} dwellMs={600} drop={dropping ? "outside" : undefined} hint={appCopy.browser.dropSaveToLibrary}>
    <NavRailItem label={appCopy.browser.library} icon={<Library />} tone="violet" active={active} dataTestClass="library-entry" onClick={onClick} />
  </NavDropTarget></Box>;
}
