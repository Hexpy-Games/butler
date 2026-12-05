import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "@/app/api.ts";
import { appCopy } from "@/app/copy.ts";
import { confirmAction } from "@/app/confirmation.ts";
import { onMemoryEvent } from "@/app/memoryEvents.ts";
import { notifyStatus } from "@/app/notifications.ts";
import type { SettingsSectionState } from "@/butler-ds";

export interface Lesson {
  id: string;
  scope: string;
  when: string;
  do: string;
  example: string;
  project_name?: string | null;
}

export function useLessons() {
  const [rows, setRows] = useState<Lesson[]>([]);
  const [state, setState] = useState<SettingsSectionState>("loading");
  const [deleting, setDeleting] = useState<string>();
  const busy = useRef(false);
  const alive = useRef(false);
  const request = useRef(0);
  const load = useCallback(async () => {
    const version = ++request.current;
    try {
      const next = await api<{ items: Lesson[] }>("/memory/lessons");
      if (alive.current && version === request.current) {
        setRows(next.items);
        setState(next.items.length ? "ready" : "empty");
      }
    } catch (error) {
      if (alive.current && version === request.current) setState("error");
      throw error;
    }
  }, []);
  const reload = useCallback(() => load().catch(() => {}), [load]);
  useEffect(() => {
    alive.current = true;
    void reload();
    const off = onMemoryEvent(event => {
      if (event.type === "stream.reconcile_required" || (event.type === "memory.operation" &&
        event.payload.kind === "consolidation" && event.payload.phase === "complete")) void reload();
    });
    return () => { alive.current = false; ++request.current; off(); };
  }, [reload]);

  const remove = async (row: Lesson) => {
    if (busy.current) return;
    busy.current = true;
    const copy = appCopy.settings.memory;
    try {
      const accepted = await confirmAction(copy.deleteLessonBody, { title: copy.deleteLessonTitle,
        confirmLabel: appCopy.common.delete, destructive: true, details: [{ text: row.do }] });
      if (!accepted) return;
      setDeleting(row.id);
      try {
        await api(`/memory/lessons/${encodeURIComponent(row.id)}`, {
          method: "DELETE", body: JSON.stringify({ scope: row.scope }),
        });
      } catch {
        await reload();
        notifyStatus(copy.deleteFailed, { id: "lesson", tone: "error" });
        return;
      }
      await reload();
      notifyStatus(copy.patternDeleted, { id: "lesson", tone: "ok" });
    } finally { busy.current = false; if (alive.current) setDeleting(undefined); }
  };
  return { rows, state, deleting, reload, remove };
}
