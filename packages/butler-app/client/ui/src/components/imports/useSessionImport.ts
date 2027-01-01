import { useEffect, useRef, useState } from "react";
import { apiErrorCode } from "@/app/api";
import {
  listSessionImports, readSessionImportRun, startSessionImport, stopSessionImport, undoSessionImport,
  type SessionImportDays, type SessionImportList, type SessionImportRun,
} from "../settings/sessionImportApi";

export function useSessionImport(open: boolean) {
  const [days, setDays] = useState<SessionImportDays>(30);
  const [picks, setPicks] = useState<Set<string>>(() => new Set());
  const [listing, setListing] = useState<{ days: SessionImportDays; view: SessionImportList } | null>(null);
  const [run, setRun] = useState<SessionImportRun | null>(null);
  const lastRun = useRef<SessionImportRun | null>(null);
  const [showResult, setShowResult] = useState(false);
  const [runRequest, setRunRequest] = useState<{ id?: string; start?: number }>({});
  const startRequest = useRef(0);
  const [starting, setStarting] = useState(false);
  const [listRequest, setListRequest] = useState(0);
  const [runError, setRunError] = useState(false);
  const [listError, setListError] = useState(false);
  const [actionError, setActionError] = useState<"start" | "stop" | "undo" | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    async function read() {
      try {
        const next = await readSessionImportRun();
        if (cancelled) return;
        const before = lastRun.current;
        lastRun.current = next;
        setRun(next);
        if (runRequest.start === startRequest.current) setStarting(false);
        setRunError(false);
        if (next.state !== "idle") {
          timer = setTimeout(() => void read(), 1000);
        } else {
          const requestedRunEnded = runRequest.id !== undefined && runRequest.id === next.run_id;
          const observedRunEnded = before && (before.state !== "idle" || before.run_id !== next.run_id);
          if (requestedRunEnded || observedRunEnded) {
            setShowResult(true);
            setPicks(new Set());
            setListing(null);
            setListRequest(request => request + 1);
            setActionError(null);
          }
        }
      } catch {
        if (cancelled) return;
        setRunError(true);
        if (lastRun.current && lastRun.current.state !== "idle") timer = setTimeout(() => void read(), 1000);
        else if (runRequest.start === startRequest.current) setStarting(false);
      }
    }
    void read();
    return () => { cancelled = true; clearTimeout(timer); };
  }, [runRequest]);

  useEffect(() => {
    setListing(null);
    if (!open) return;
    let cancelled = false;
    setListError(false);
    void listSessionImports(days)
      .then(view => { if (!cancelled) setListing({ days, view }); })
      .catch(() => { if (!cancelled) setListError(true); });
    return () => { cancelled = true; };
  }, [open, days, listRequest]);

  const list = listing?.days === days ? listing.view : null;
  const selected = list?.conversations.filter(item => !item.imported && picks.has(item.id)) ?? [];
  const pick = (ids: string[], checked: boolean) => setPicks(previous => {
    const next = new Set(previous);
    for (const id of ids) {
      if (checked) next.add(id);
      else next.delete(id);
    }
    return next;
  });

  const undoableId = run?.state === "idle" && run.undoable ? run.run_id : undefined;
  async function work(action: NonNullable<typeof actionError>) {
    if (busy || (action === "start" && !selected.length) || (action === "undo" && !undoableId)) return;
    const start = action === "start" ? ++startRequest.current : undefined;
    if (start !== undefined) setStarting(true);
    setBusy(true);
    setActionError(null);
    try {
      if (action === "stop") {
        await stopSessionImport();
      } else if (action === "start") {
        const started = await startSessionImport(selected.map(item => item.id));
        setRunRequest({ id: started.run_id, start });
      } else if (undoableId) {
        const started = await undoSessionImport(undoableId);
        setRunRequest({ id: started.run_id });
      }
    } catch (error) {
      if (apiErrorCode(error) === "import_running") setRunRequest({ start });
      else {
        if (start !== undefined) setStarting(false);
        setActionError(action);
      }
    } finally {
      setBusy(false);
    }
  }

  return {
    days, changeDays: setDays, picks, pick, list, selected, run, busy, starting, undoableId, showResult,
    startFailed: actionError === "start",
    retry: runError ? () => setRunRequest(request => ({ ...request }))
      : actionError && (actionError !== "start" || selected.length) ? () => void work(actionError) : undefined,
    retryList: listError ? () => setListRequest(request => request + 1) : undefined,
    start: () => work("start"),
    stop: () => work("stop"),
    undo: () => void work("undo"),
    clearError: () => setActionError(null),
    more: () => { setShowResult(false); setActionError(null); },
  };
}
