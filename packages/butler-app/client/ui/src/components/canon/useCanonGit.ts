import { useCallback, useMemo, useSyncExternalStore } from "react";
import { getCanonGit, type CanonGitLink, type CanonGitLinkState, type CanonGitRef } from "@/app/canonApi.ts";
import { singleFlight, subscribeCanonChanges } from "@/app/canonEvents.ts";
import { subscribeCanonGitEvents } from "@/app/canonGit.ts";

/** A link as the views show it: `state` is absent until the first answer. */
export type CanonGitShownLink = Omit<CanonGitLink, "state"> & { state: CanonGitLinkState | undefined };
type Snapshot = { links?: CanonGitLink[]; failed?: boolean };
type Reader = { snapshot: Snapshot; listeners: Set<() => void>; refresh: () => void; unsubscribe: () => void };
const pending: Snapshot = {};
const readers = new Map<string, Reader>();

function createReader(projectId: string): Reader {
  let queued = false;
  const entry: Reader = { snapshot: pending, listeners: new Set(), refresh: () => {}, unsubscribe: () => {} };
  const read = singleFlight(async () => {
    if (readers.get(projectId) !== entry) return;
    let snapshot: Snapshot;
    try { snapshot = { links: (await getCanonGit(projectId)).links }; }
    catch { snapshot = entry.snapshot.links ? entry.snapshot : { failed: true }; }
    if (readers.get(projectId) !== entry) return;
    entry.snapshot = snapshot;
    for (const notify of entry.listeners) notify();
  });
  entry.refresh = () => {
    if (queued) return;
    queued = true;
    queueMicrotask(() => { queued = false; void read(); });
  };
  const offCanon = subscribeCanonChanges(entry.refresh, { projectId });
  const offEvents = subscribeCanonGitEvents(entry.refresh);
  window.addEventListener("focus", entry.refresh);
  entry.unsubscribe = () => { offCanon(); offEvents(); window.removeEventListener("focus", entry.refresh); };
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

/** The epic's links in order with their state in the repository; an epic without links reads nothing. */
export function useCanonGitLinks(epic: { id: string; project_id: string; git?: CanonGitRef[] }): CanonGitShownLink[] {
  const { id, project_id: projectId, git } = epic;
  const linked = Boolean(git?.length);
  const subscribe = useCallback((notify: () => void) => linked ? mount(projectId, notify) : () => {}, [linked, projectId]);
  const read = useCallback(() => linked ? readers.get(projectId)?.snapshot ?? pending : pending, [linked, projectId]);
  const snapshot = useSyncExternalStore(subscribe, read);
  const answers = useMemo(() => new Map(snapshot.links?.filter(link => link.epic_id === id)
    .map(link => [`${link.kind}\n${link.repo}\n${link.ref}`, link])), [snapshot, id]);
  return (git ?? []).map(ref => {
    const answer = answers.get(`${ref.kind}\n${ref.repo}\n${ref.ref}`);
    return { ...ref, epic_id: id, title: answer?.title ?? null, state: snapshot.failed ? "unknown" : answer?.state };
  });
}
