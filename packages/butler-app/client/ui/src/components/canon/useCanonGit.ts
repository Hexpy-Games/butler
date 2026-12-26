import { useCallback, useMemo, useSyncExternalStore } from "react";
import { getCanonGit, type CanonGitHosting, type CanonGitLink, type CanonGitLinks, type CanonGitLinkState, type CanonGitRef } from "@/app/canonApi.ts";
import { singleFlight, subscribeCanonChanges } from "@/app/canonEvents.ts";
import { subscribeCanonGitEvents } from "@/app/canonGit.ts";
import { useButlerStore } from "@/app/store.ts";

/** A link as the views show it: `state` is absent until the first answer. */
export type CanonGitShownLink = Omit<CanonGitLink, "state"> & { state: CanonGitLinkState | null | undefined };
type Snapshot = { links?: CanonGitLink[]; hosting?: CanonGitHosting; failed?: boolean };
type Reader = { snapshot: Snapshot; listeners: Set<() => void>; refresh: () => void; unsubscribe: () => void };
const pending: Snapshot = {};
const readers = new Map<string, Reader>();

function createReader(projectId: string): Reader {
  let queued = false;
  const entry: Reader = { snapshot: pending, listeners: new Set(), refresh: () => {}, unsubscribe: () => {} };
  const show = (snapshot: Snapshot) => {
    entry.snapshot = snapshot;
    for (const notify of entry.listeners) notify();
  };
  // An answer made under the other setting is stale: it is not shown and a local read starts, once until one agrees.
  let reread = false;
  const stale = (answer: CanonGitLinks) => {
    const differs = answer.hosting.enabled !== useButlerStore.getState().settings.github_status_enabled;
    if (!differs) reread = false;
    return differs;
  };
  const readAgain = () => {
    if (reread) return false;
    reread = true;
    entry.refresh();
    return true;
  };
  // Runs beside the local read, so a new trigger shows the repository without waiting for GitHub.
  const readRemote = singleFlight(async () => {
    if (readers.get(projectId) !== entry || !entry.snapshot.hosting?.ask) return;
    // A failed read keeps what is shown.
    const answer = await getCanonGit(projectId, true).catch(() => null);
    // A newer local answer may have stopped the asking meanwhile.
    if (!answer || readers.get(projectId) !== entry || !entry.snapshot.hosting?.ask) return;
    if (stale(answer)) readAgain();
    else show(answer);
  });
  const read = singleFlight(async () => {
    if (readers.get(projectId) !== entry) return;
    const answer = await getCanonGit(projectId).catch(() => null);
    if (readers.get(projectId) !== entry) return;
    // The local read after a stale one decides.
    if (answer && stale(answer) && readAgain()) return;
    show(answer ?? (entry.snapshot.links ? entry.snapshot : { failed: true }));
    if (answer?.hosting.ask) void readRemote();
  });
  entry.refresh = () => {
    if (queued) return;
    queued = true;
    queueMicrotask(() => { queued = false; void read(); });
  };
  const offCanon = subscribeCanonChanges(entry.refresh, { projectId });
  const offEvents = subscribeCanonGitEvents(entry.refresh);
  const offSetting = useButlerStore.subscribe((state, previous) => {
    if (state.settings.github_status_enabled !== previous.settings.github_status_enabled) entry.refresh();
  });
  window.addEventListener("focus", entry.refresh);
  entry.unsubscribe = () => { offCanon(); offEvents(); offSetting(); window.removeEventListener("focus", entry.refresh); };
  return entry;
}

function mount(projectId: string, listener: () => void) {
  let reader = readers.get(projectId);
  if (!reader) {
    reader = createReader(projectId);
    readers.set(projectId, reader);
  }
  const current = reader;
  current.listeners.add(listener);
  current.refresh();
  return () => {
    current.listeners.delete(listener);
    // Cards moving between places in one commit unsubscribe before they subscribe again: keep their reader.
    queueMicrotask(() => {
      if (!current.listeners.size && readers.get(projectId) === current) { current.unsubscribe(); readers.delete(projectId); }
    });
  };
}

/** The epic's links in order with their state, and what is known about GitHub; an epic without links reads nothing. */
export function useCanonGitLinks(epic: { id: string; project_id: string; git?: CanonGitRef[] }): { links: CanonGitShownLink[]; hosting: CanonGitHosting | undefined } {
  const { id, project_id: projectId, git } = epic;
  const linked = Boolean(git?.length);
  const subscribe = useCallback((notify: () => void) => linked ? mount(projectId, notify) : () => {}, [linked, projectId]);
  const read = useCallback(() => linked ? readers.get(projectId)?.snapshot ?? pending : pending, [linked, projectId]);
  const snapshot = useSyncExternalStore(subscribe, read);
  const answers = useMemo(() => new Map(snapshot.links?.filter(link => link.epic_id === id)
    .map(link => [`${link.kind}\n${link.repo}\n${link.ref}`, link])), [snapshot, id]);
  const links: CanonGitShownLink[] = (git ?? []).map(ref => {
    const answer = answers.get(`${ref.kind}\n${ref.repo}\n${ref.ref}`);
    return { ...ref, epic_id: id, title: answer?.title ?? null, pull: answer?.pull ?? null, state: snapshot.failed ? "unknown" : answer?.state };
  });
  return { links, hosting: snapshot.hosting };
}
