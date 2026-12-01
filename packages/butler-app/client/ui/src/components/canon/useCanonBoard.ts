import { apiErrorCode } from "@/app/api.ts";
import { readCanonProgress } from "./canonProgressSource.ts";
import { useCanonSidebarState } from "@/app/canonSidebarState.ts";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCanon, getCanonEpic, editCanonEpic, type CanonOverview, type EpicDetail, type EpicInput, type EpicProgressSnapshot } from "@/app/canonApi.ts";
import { singleFlight, subscribeCanonChanges } from "@/app/canonEvents.ts";
import { notifyStatus } from "@/app/notifications.ts";
import { useCanonMove } from "./useCanonMove.ts";
import { canonWriteFailure } from "./canonFeedback.ts";

/** A mounted project owns its reads; event bursts coalesce and stale reads never win. */
export function useCanonBoard(projectId: string) {
  const [canon, setCanon] = useState<CanonOverview | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [detail, setDetail] = useState<EpicDetail | null>(null);
  const [tasks, setTasks] = useState<EpicProgressSnapshot | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [missing, setMissing] = useState(false);
  const [busy, setBusy] = useState(false);
  const generation = useRef(0);
  const selectedRef = useRef(selected);
  const mounted = useRef(true);
  selectedRef.current = selected;
  const movingRef = useRef(false);
  const read = useCallback(async () => {
    if (movingRef.current) return;
    const epoch = ++generation.current;
    const id = selectedRef.current;
    try {
      const board = await getCanon(projectId);
      const exists = id && (board.backlog.some(epic => epic.id === id) || board.plans.some(plan => plan.works.some(epic => epic.id === id)));
      const [epic, queue] = await Promise.all([exists ? getCanonEpic(id) : null, exists ? readCanonProgress(id) : null]);
      if (!mounted.current || epoch !== generation.current) return;
      useCanonSidebarState.getState().rememberCanon(board);
      setCanon(board); setDetail(epic); setTasks(queue); setMissing(Boolean(id && !exists)); setError(null);
    } catch (error) {
      if (mounted.current && epoch === generation.current) {
        if (apiErrorCode(error) === "work_model_not_found") { setDetail(null); setTasks(null); setMissing(true); setError(null); }
        else {
          if (apiErrorCode(error) === "butler_account_signed_out") useCanonSidebarState.getState().forgetSidebar(projectId);
          setError(error);
        }
      }
    }
  }, [projectId]);
  const refresh = useMemo(() => singleFlight(read), [read]);
  const drag = useCanonMove(canon, setCanon, refresh, () => { generation.current++; }, movingRef);
  useEffect(() => {
    mounted.current = true;
    let queued = false;
    const unsubscribe = subscribeCanonChanges(() => {
      if (queued) return;
      queued = true;
      queueMicrotask(() => { queued = false; if (mounted.current) void refresh(); });
    }, { projectId });
    return () => { mounted.current = false; generation.current++; unsubscribe(); };
  }, [projectId, refresh]);
  useEffect(() => { void refresh(); }, [refresh, selected]);
  const select = (id: string | null) => {
    if (id === selectedRef.current) return;
    generation.current++;
    selectedRef.current = id;
    setSelected(id); setDetail(null); setTasks(null); setMissing(false);
  };
  const write = async (input: EpicInput, message?: string): Promise<boolean> => {
    if (!detail || busy) return false;
    setBusy(true);
    try {
      await editCanonEpic(detail.id, { ...input, expected_revision: input.expected_revision ?? detail.revision });
      if (message) notifyStatus(message);
      await refresh();
      return true;
    } catch (error) { await canonWriteFailure(error, refresh); return false; }
    finally { if (mounted.current) setBusy(false); }
  };
  return { canon, selected, detail, tasks, error, missing, busy, refresh, select, write, move: drag.move, moving: drag.moving };
}
