import { useEffect, useState } from "react";
import { useButlerStore } from "@/app/store.ts";
import { sessionFromNavigation } from "@/app/utils.ts";
import { getCanon, getCanonEpic } from "@/app/canonApi.ts";
import { singleFlight, subscribeCanonChanges } from "@/app/canonEvents.ts";
import { useCanonSidebarState } from "@/app/canonSidebarState.ts";

const reads = new Map<string, Promise<void>>();
function readProject(projectId: string): Promise<void> {
  const existing = reads.get(projectId);
  if (existing) return existing;
  const read = getCanon(projectId).then(canon => {
    if (reads.get(projectId) === read) useCanonSidebarState.getState().rememberCanon(canon);
  });
  reads.set(projectId, read);
  void read.catch(() => { if (reads.get(projectId) === read) reads.delete(projectId); });
  return read;
}
const refreshes = new Map<string, () => Promise<void>>();
function refreshProject(projectId: string) {
  let refresh = refreshes.get(projectId);
  if (!refresh) {
    refresh = singleFlight(() => { reads.delete(projectId); return readProject(projectId).catch(() => {}); });
    refreshes.set(projectId, refresh);
  }
  void refresh();
}
/** Each 과제's project, read once: a conversation outside the project can work on it. */
const epicProjects = new Map<string, Promise<string>>();
function epicProject(epicId: string): Promise<string> {
  let read = epicProjects.get(epicId);
  if (!read) {
    read = getCanonEpic(epicId).then(epic => epic.project_id);
    epicProjects.set(epicId, read);
    read.catch(() => epicProjects.delete(epicId));
  }
  return read;
}
/** Sidebar data wins immediately; a direct conversation entry reads canon once. `stepId`: a 과제 in the conversation's order. */
export function useActiveCanonEpic(stepId?: string) {
  const sessionId = useButlerStore(state => state.activeChatId);
  const ownProject = useButlerStore(state => sessionFromNavigation(state.navigation, state.activeChatId)?.project_id);
  const [step, setStep] = useState<{ id: string; projectId: string }>();
  const projectId = ownProject ?? (step && step.id === stepId ? step.projectId : undefined);
  useEffect(() => {
    if (ownProject || !stepId) return;
    let current = true;
    void epicProject(stepId).then(project => { if (current) setStep({ id: stepId, projectId: project }); }, () => {});
    return () => { current = false; };
  }, [ownProject, stepId]);
  const match = useCanonSidebarState(state => state.sessions[sessionId]?.[0]);
  useEffect(() => {
    if (!projectId) return;
    if (!useCanonSidebarState.getState().sessions[sessionId]) void readProject(projectId).catch(() => {});
    return subscribeCanonChanges(() => {
      refreshProject(projectId);
    }, { projectId });
  }, [projectId, sessionId]);
  return match;
}
