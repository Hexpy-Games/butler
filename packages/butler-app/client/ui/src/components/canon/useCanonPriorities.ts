import { useCallback, useEffect, useRef, useState } from "react";
import { getCanonPriorities, type CanonPriorities } from "@/app/canonApi.ts";
import { subscribeCanonChanges } from "@/app/canonEvents.ts";
import { notifyError } from "@/app/notifications.ts";
import { appCopy } from "@/app/copy.ts";
export function useCanonPriorities(projectId: string) {
  const [priorities, setPriorities] = useState<CanonPriorities | null>(null);
  const epoch = useRef(0);
  const refresh = useCallback(async () => {
    const current = ++epoch.current;
    try {
      const priorities = await getCanonPriorities(projectId);
      if (current === epoch.current) setPriorities(priorities);
    } catch (error) {
      if (current === epoch.current) notifyError(error, appCopy.interfaceFeedback.requestFailed);
    }
  }, [projectId]);
  useEffect(() => {
    setPriorities(null);
    void refresh();
    let queued = false, active = true;
    const unsubscribe = subscribeCanonChanges(event => {
      if (event && (!("kind" in event) || (event.kind !== "priority" && event.kind !== "all"))) return;
      if (queued) return;
      queued = true;
      queueMicrotask(() => { queued = false; if (active) void refresh(); });
    }, { projectId });
    return () => { active = false; epoch.current++; unsubscribe(); };
  }, [projectId, refresh]);
  return { priorities, refresh };
}
