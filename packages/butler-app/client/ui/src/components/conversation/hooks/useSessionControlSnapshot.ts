import { appCopy } from "@/app/copy.ts";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "@/app/api.ts";
import { notifyError } from "@/app/notifications.ts";
import { isServerBackedSessionId } from "@/app/sessionIds.ts";
import { useButlerStore } from "@/app/store.ts";
import { useServerControls } from "@/app/serverControls.ts";
import type { ControlsLoadState, SessionControlsView } from "@/app/types.ts";
import type { ComposerControlPatch } from "./useComposerControls.ts";

export function useSessionControlSnapshot(activeChatId: string) {
  const [snapshot, setSnapshot] = useState<SessionControlsView | null>(null);
  const [loadState, setLoadState] =
    useState<ControlsLoadState>("loading");
  const activeChatRef = useRef(activeChatId);
  activeChatRef.current = activeChatId;
  const [saving, setSaving] = useState(0);
  const pushed = useServerControls((state) => state.bySession[activeChatId]);

  // A change made elsewhere lands after this composer's own writes are answered.
  useEffect(() => {
    if (saving || !pushed) return;
    setSnapshot((current) => current?.session_id === pushed.session_id && pushed.revision > current.revision
      ? { ...current, ...pushed }
      : current);
  }, [pushed, saving, snapshot]);

  useEffect(() => {
    let cancelled = false;
    setSnapshot(null);
    if (!isServerBackedSessionId(activeChatId)) {
      // A conversation still being created shows the controls its draft chose.
      const { optimisticSessionStart: start, modelCatalog } = useButlerStore.getState();
      if (start?.id === activeChatId && start.controls) {
        setSnapshot({ session_id: activeChatId, controls: start.controls, revision: 0, catalog_generation: modelCatalog.generation });
      }
      setLoadState("ready");
      return;
    }
    setLoadState("loading");
    api<SessionControlsView>(
      `/sessions/${encodeURIComponent(activeChatId)}/controls`,
    )
      .then((data) => {
        if (cancelled) return;
        setSnapshot(data);
        setLoadState("ready");
      })
      .catch((error) => {
        if (cancelled) return;
        setLoadState("error");
        notifyError(error, appCopy.interfacePanels.controlsFailed, {
          id: `session-controls-${activeChatId}`,
        });
      });
    return () => {
      cancelled = true;
    };
  }, [activeChatId]);

  const persist = useCallback(
    (partial: ComposerControlPatch) => {
      if (!isServerBackedSessionId(activeChatId)) return;
      setSaving((count) => count + 1);
      void api<SessionControlsView>(
        `/sessions/${encodeURIComponent(activeChatId)}/controls`,
        {
          method: "PATCH",
          body: JSON.stringify(partial),
        },
      )
        .then((data) => {
          if (activeChatRef.current !== activeChatId) return;
          setSnapshot((current) => current && current.revision > data.revision ? current : data);
          setLoadState("ready");
        })
        .catch((error) => {
          notifyError(error, appCopy.interfacePanels.controlsFailed, {
            id: `session-controls-${activeChatId}`,
          });
        })
        .finally(() => setSaving((count) => count - 1));
    },
    [activeChatId],
  );

  /** Rereads the controls in place, without returning to the loading state. */
  const reload = useCallback(() => {
    if (!isServerBackedSessionId(activeChatId)) return;
    void api<SessionControlsView>(
      `/sessions/${encodeURIComponent(activeChatId)}/controls`,
    )
      .then((data) => {
        if (activeChatRef.current !== activeChatId) return;
        setSnapshot((current) => current && current.revision > data.revision ? current : data);
        setLoadState("ready");
      })
      .catch((error) => {
        notifyError(error, appCopy.interfacePanels.controlsFailed, {
          id: `session-controls-${activeChatId}`,
        });
      });
  }, [activeChatId]);

  // Events lost in a stream gap may have changed the controls.
  useEffect(() => useServerControls.subscribe((state, previous) => {
    if (state.gaps !== previous.gaps) reload();
  }), [reload]);

  // A chat without controls of its own follows Settings, which can change on another device.
  useEffect(() => useButlerStore.subscribe(({ settings }, { settings: previous }) => {
    if (settings.model !== previous.model || settings.reasoning_effort !== previous.reasoning_effort) reload();
  }), [reload]);

  return { loadState, persist, reload, saving: saving > 0, snapshot };
}
