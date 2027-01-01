import { DEFAULT_RIGHT_PANEL_WIDTH } from "@/app/panelSizing.ts";
import { isSettingsWindow } from "@/app/settingsWindow";
import { startupResourceReady } from "@/app/startupReady";
import { useEffect, useRef, useState } from "react";
import { useNewChatStore } from "@/stores/newChatStore.ts";
import { connectBrowser } from "@/components/browser/browserBridge";
import { api, apiErrorCode } from "@/app/api.ts";
import { appCopy } from "@/app/copy.ts";
import { useOrganization } from "@/app/space/organization";
import { EMPTY_NAVIGATION } from "@/app/constants.ts";
import {
  messageListSyncCursor,
  readCachedMessageList,
  writeCachedMessageList,
} from "@/app/messageCache.ts";
import {
  readCachedAppUiState,
  writeCachedAppUiState,
} from "@/app/appUiStateCache.ts";
import { readCachedSettings } from "@/app/settingsCache.ts";
import { notifyError } from "@/app/notifications.ts";
import { isDraftChatId, sessionFromNavigation } from "@/app/utils.ts";
import { isServerBackedSessionId } from "@/app/sessionIds.ts";
import { settleSessionViewLoad, startSessionViewLoad } from "@/app/sessionViewLoad.ts";
import {
  messageListViewFromSessionView,
  selectActiveSessionView,
  useButlerStore,
} from "@/app/store.ts";
import type {
  MessageListView,
  ModelCatalogView,
  NavigationView,
  SessionView,
  SettingsView,
} from "@/app/types.ts";
import { userWallpaperModules } from "@/app/userWallpaperModules.ts";
import { recoverBootstrapResource } from "./bootstrapResource.ts";
import { liveEventReconnectDelayMs } from "./live-session/liveEventReconnect.ts";
import { noteSettingsSnapshotRequest } from "./live-session/liveSettingsSync.ts";
import { computerNeedsUser, markComputerReached, markComputerUnreachable } from "@/app/computerEvents";
import { useLiveSessionEvents } from "./live-session/useLiveSessionEvents.ts";

export function useAppBootstrap() {
  useLiveSessionEvents();
  const activeChatId = useButlerStore((state) => state.activeChatId);
  const activeSessionView = useButlerStore(state => selectActiveSessionView(state));
  const setModelCatalog = useButlerStore((state) => state.setModelCatalog);
  const setModelCatalogState = useButlerStore(
    (state) => state.setModelCatalogState,
  );
  const setSettings = useButlerStore((state) => state.setSettings);
  const setMessages = useButlerStore((state) => state.setMessages);
  const setMessageListView = useButlerStore(
    (state) => state.setMessageListView,
  );
  const setSessionView = useButlerStore((state) => state.setSessionView);
  const setSummary = useButlerStore((state) => state.setSummary);
  const setTurnProgress = useButlerStore((state) => state.setTurnProgress);
  const setStatus = useButlerStore((state) => state.setStatus);
  const hydrateUiState = useButlerStore((state) => state.hydrateUiState);
  const hydrateFreshUiState = useButlerStore(
    (state) => state.hydrateFreshUiState,
  );
  const messageCacheTimerRef = useRef<
    ReturnType<typeof setTimeout> | undefined
  >(undefined);
  const uiStateHydratedRef = useRef(false);
  const restoredChatRef = useRef<string | null>(null);
  const [landing] = useState(() => Boolean(useNewChatStore.getState().shown));
  const outageNotifiedRef = useRef(false);
  const uiStateTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined,
  );


  // User wallpaper modules; `wallpaper.modules.updated` refreshes them live.
  useEffect(() => {
    void userWallpaperModules.refresh();
  }, []);

  useEffect(() => {
    if (isSettingsWindow()) return; // The main window owns the saved UI state and the browser.
    let cancelled = false;
    async function restoreUiState() {
      try {
        const snapshot = await readCachedAppUiState();
        if (!cancelled && snapshot) {
          // A setup landing on the new chat keeps it; the saved chat would show the waiting screen in between.
          hydrateUiState(landing ? { ...snapshot, active_session_id: "draft:chat" } : snapshot);
          useOrganization.setState({ tab: snapshot.space_tab, collapsed: snapshot.space_collapsed_keys });
        } else if (!cancelled) {
          hydrateFreshUiState();
        }
      } finally {
        if (!cancelled) {
          uiStateHydratedRef.current = true;
          connectBrowser();
          const section = new URLSearchParams(window.location.search).get("settings");
          if (section) useButlerStore.getState().openSettings(section);
          const restored = useButlerStore.getState().activeChatId;
          if (isDraftChatId(restored)) startupResourceReady("messages");
          else restoredChatRef.current = restored;
        }
      }
    }
    restoreUiState();
    const save = () => {
      if (!uiStateHydratedRef.current) return;
      if (uiStateTimerRef.current) clearTimeout(uiStateTimerRef.current);
      uiStateTimerRef.current = setTimeout(() => {
        const current = useButlerStore.getState();
        const organization = useOrganization.getState();
        void writeCachedAppUiState({
          active_session_id: current.activeChatId,
          left_open: current.leftOpen,
          right_open: false,
          session_info_open: current.sessionInfoOpen,
          task_graph_enabled: current.taskGraphEnabled,
          right_tab: "summary",
          left_panel_width: current.leftPanelWidth,
          right_panel_width: DEFAULT_RIGHT_PANEL_WIDTH,
          sidebar_chats_collapsed: current.sidebarChatsCollapsed,
          sidebar_projects_collapsed: current.sidebarProjectsCollapsed,
          sidebar_collapsed_project_ids: current.sidebarCollapsedProjectIds,
          space_tab: organization.tab,
          space_collapsed_keys: organization.collapsed,
        });
      }, 250);
    };
    const unsubscribeOrganization = useOrganization.subscribe((state, previous) => {
      if (state.tab !== previous.tab || state.collapsed !== previous.collapsed) save();
    });
    const unsubscribe = useButlerStore.subscribe((state, previous) => {
      if (!uiStateHydratedRef.current) return;
      const changed =
        state.activeChatId !== previous.activeChatId ||
        state.leftOpen !== previous.leftOpen ||
        state.sessionInfoOpen !== previous.sessionInfoOpen ||
        state.taskGraphEnabled !== previous.taskGraphEnabled ||
        state.leftPanelWidth !== previous.leftPanelWidth ||
        state.sidebarChatsCollapsed !== previous.sidebarChatsCollapsed ||
        state.sidebarProjectsCollapsed !== previous.sidebarProjectsCollapsed ||
        state.sidebarCollapsedProjectIds !==
          previous.sidebarCollapsedProjectIds;
      if (!changed) return;
      save();
    });
    return () => {
      cancelled = true;
      unsubscribe();
      unsubscribeOrganization();
      if (uiStateTimerRef.current) clearTimeout(uiStateTimerRef.current);
    };
  }, [hydrateFreshUiState, hydrateUiState]);

  useEffect(() => {
    const abortController = new AbortController();
    const requestGeneration = useButlerStore.getState().navigationGeneration;
    void recoverBootstrapResource({
      load: () => api<NavigationView>("/navigation"),
      onReady: (navigation) => {
        useButlerStore.getState().setNavigation(navigation, { requestGeneration });
        startupResourceReady("navigation");
      },
      onUnavailable: () => {
        useButlerStore.getState().setNavigation(EMPTY_NAVIGATION, { requestGeneration });
        startupResourceReady("navigation");
      },
      isCancelled: () => abortController.signal.aborted,
      signal: abortController.signal,
    });
    return () => {
      abortController.abort();
    };
  }, []);

  useEffect(() => {
    const abortController = new AbortController();
    void recoverBootstrapResource({
      load: () => api<ModelCatalogView>("/model-catalog"),
      onReady: (catalog) => { setModelCatalog(catalog); startupResourceReady("catalog"); },
      onUnavailable: () => {
        setModelCatalogState("error");
        startupResourceReady("catalog");
      },
      isCancelled: () => abortController.signal.aborted,
      signal: abortController.signal,
    });
    return () => {
      abortController.abort();
    };
  }, [setModelCatalog, setModelCatalogState]);

  useEffect(() => {
    const abortController = new AbortController();
    void recoverBootstrapResource({
      load: () => {
        // Replayed settings.updated events older than this snapshot are already in it.
        noteSettingsSnapshotRequest();
        return api<SettingsView>("/settings");
      },
      onReady: (settings) => { setSettings(settings); startupResourceReady("settings"); },
      onUnavailable: () => {
        setSettings(readCachedSettings());
        startupResourceReady("settings");
      },
      isCancelled: () => abortController.signal.aborted,
      signal: abortController.signal,
    });
    return () => {
      abortController.abort();
    };
  }, [setSettings]);

  useEffect(() => {
    void api("/updates/check", {
      method: "POST",
      body: JSON.stringify({ component: "app" }),
    }).catch(() => undefined);
  }, []);

  useEffect(() => {
    let cancelled = false;
    let retryTimer: ReturnType<typeof setTimeout> | undefined;
    let failures = 0;
    /** Also a chat the user opened, when it has nothing to show. */
    const leaveGoneChat = () => {
      const { messageLoadPending, openNewChat } = useButlerStore.getState();
      if (cancelled || (restoredChatRef.current !== activeChatId && !messageLoadPending)) return;
      restoredChatRef.current = null;
      void openNewChat();
    };
    async function loadMessages() {
      if (!activeSessionView) return;
      if (isDraftChatId(activeChatId)) {
        setMessages([]);
        setSummary(null);
        setTurnProgress({});
        setStatus({ label: "ready", tone: "ok" });
        if (uiStateHydratedRef.current) startupResourceReady("messages");
        return;
      }
      if (!isServerBackedSessionId(activeChatId)) {
        leaveGoneChat();
        return;
      }
      startSessionViewLoad();
      let cached: MessageListView | null = null;
      try {
        cached = await readCachedMessageList(activeChatId);
      } catch {
        // Cache reads are opportunistic; fall through to the server.
      }
      if (cancelled) return;
      if (cached && messageListSyncCursor(cached) > 0) {
        setMessageListView(cached);
        setStatus({ label: "ready", tone: "ok" });
      }
      // The window opens on the cached chat or its loading state; the server's answer fills it in.
      startupResourceReady("messages");
      await loadSessionView(cached === null);
    }
    async function loadSessionView(notify: boolean) {
      retryTimer = undefined;
      try {
        const data = await api<SessionView>(
          `/session-view?session_id=${encodeURIComponent(activeChatId)}`,
        );
        if (cancelled) return;
        setSessionView(data);
        outageNotifiedRef.current = false;
        settleSessionViewLoad(activeChatId);
        markComputerReached(sessionFromNavigation(useButlerStore.getState().navigation, activeChatId)?.computer_id);
        if (restoredChatRef.current === activeChatId) restoredChatRef.current = null;
        setStatus({ label: "ready", tone: "ok" });
        void writeCachedMessageList(activeChatId, messageListViewFromSessionView(data));
      } catch (error) {
        if (cancelled) return;
        const computerId = sessionFromNavigation(useButlerStore.getState().navigation, activeChatId)?.computer_id;
        markComputerUnreachable(computerId, error);
        settleSessionViewLoad(activeChatId);
        // Only the server's answer says the chat is gone; anything else may pass, unless its computer's notice asks the user to act.
        const gone = apiErrorCode(error) === "session_not_found";
        const retrying = !gone && !(computerId && computerNeedsUser(error));
        // One toast per outage, also when the user opens chats meanwhile.
        if (notify && !(retrying && outageNotifiedRef.current)) {
          notifyError(error, appCopy.interfaceFeedback.chatLoadFailed, {
            id: `message-load-${activeChatId}`,
          });
        }
        if (notify && retrying) outageNotifiedRef.current = true;
        setStatus({ label: "ready", tone: "ok" });
        if (gone) leaveGoneChat();
        else if (retrying) retryTimer = setTimeout(() => void loadSessionView(false), liveEventReconnectDelayMs(failures++));
      }
    }
    const unsubscribe = useButlerStore.subscribe((state, previous) => {
      if (state.liveConnectionLost || !previous.liveConnectionLost) return;
      // The connection is back: do not sit out the rest of the delay.
      failures = 0;
      if (!retryTimer) return;
      clearTimeout(retryTimer);
      void loadSessionView(false);
    });
    loadMessages();
    return () => {
      cancelled = true;
      clearTimeout(retryTimer);
      unsubscribe();
    };
  }, [
    activeChatId,
    activeSessionView,
    setMessageListView,
    setMessages,
    setStatus,
    setSummary,
    setTurnProgress,
  ]);

  useEffect(() => {
    if (!activeSessionView || !isServerBackedSessionId(activeChatId)) return;
    const scheduleSave = () => {
      if (messageCacheTimerRef.current)
        clearTimeout(messageCacheTimerRef.current);
      messageCacheTimerRef.current = setTimeout(() => {
        const state = useButlerStore.getState();
        if (state.activeChatId !== activeChatId) return;
        void writeCachedMessageList(activeChatId, {
          chat_id: activeChatId,
          messages: state.messages,
          turn_progress: state.turnProgress,
        });
      }, 250);
    };
    const unsubscribe = useButlerStore.subscribe((state, previous) => {
      if (
        state.messages !== previous.messages ||
        state.turnProgress !== previous.turnProgress
      ) {
        scheduleSave();
      }
    });
    return () => {
      unsubscribe();
      if (messageCacheTimerRef.current)
        clearTimeout(messageCacheTimerRef.current);
    };
  }, [activeChatId, activeSessionView]);
}
