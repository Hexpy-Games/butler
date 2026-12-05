import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "@/app/api.ts";
import { appCopy } from "@/app/copy.ts";
import { onMemoryEvent } from "@/app/memoryEvents.ts";
import { notifyStatus } from "@/app/notifications.ts";
import type { SettingsSectionState } from "@/butler-ds";

export interface Lesson {
  id: string;
  scope: string;
  when: string;
  do: string;
  example: string;
  on: boolean;
  project_name?: string | null;
}

export function useLessons() {
  const [rows, setRows] = useState<Lesson[]>([]);
  const [state, setState] = useState<SettingsSectionState>("loading");
  const [busy, setBusy] = useState<string>();
  const changing = useRef(false);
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

  const change = async (row: Lesson, input: { op: "retire" | "restore" } | { op: "edit"; when: string; do: string }) => {
    if (changing.current) return false;
    changing.current = true;
    setBusy(row.id);
    try {
      try {
        await api(`/memory/lessons/${encodeURIComponent(row.id)}`, {
          method: "POST", body: JSON.stringify({ scope: row.scope, ...input }),
        });
      } catch {
        await reload();
        notifyStatus(appCopy.settings.memory.lessonFailed, { id: "lesson", tone: "error" });
        return false;
      }
      await reload();
      return true;
    } finally {
      changing.current = false;
      if (alive.current) setBusy(undefined);
    }
  };
  return {
    rows, state, busy, reload,
    toggle: (row: Lesson) => change(row, { op: row.on ? "retire" : "restore" }),
    save: (row: Lesson, when: string, action: string) => change(row, { op: "edit", when, do: action }),
  };
}
