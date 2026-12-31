import { isSettingsWindow } from "@/app/settingsWindow";
import { publishCanonQueueEvent } from "@/app/canonQueue.ts";
import { publishCanonTrustEvent } from "@/app/canonTrust.ts";
import { reportBlock } from "../../../../../../butler-protocol/src/answer-blocks-parse";
import { notifyStatus } from "@/app/notifications.ts";
import { publishDocumentEvent } from "@/app/documentEvents";
import { publishSessionControlsEvent } from "@/app/serverControls.ts";
import { publishCanonProposalEvent } from "@/app/canonProposals.ts";
import { publishPendingAsksEvent } from "@/app/pendingAsks.ts";
import { publishBackgroundCommandsEvent } from "@/app/backgroundCommands.ts";
import { publishCanonEvent } from "@/app/canonEvents.ts";
import { publishCanonGitEvent } from "@/app/canonGit.ts";
import { publishChatGptEvent } from "@/app/chatGptEvents.ts";
import { receiveModelThinking, reconcileModelThinking, abandonModelThinking } from "@/app/modelThinking";
import { subscribeNativeUpdateProgress, refreshUpdateProgress } from "@/stores/updateProgressStore";
import { receiveUpdateProgress } from "@/stores/updateProgressStore";
import { authorityPermissionsChanged } from "@/app/authorityPermissionEvents.ts";
import { receiveTaskGraphEvent, refreshVisibleTaskGraphs } from "@/app/taskGraphState.ts";
import { receiveModelCatalogEvent, reloadModelCatalog } from "@/app/modelCatalogEvents.ts";
import { publishMemoryEvent } from "@/app/memoryEvents.ts";
import { publishComputerEvent } from "@/app/computerEvents.ts";
import { publishConnectorEvent } from "@/components/settings/connections/connectorEvents";
import { publishLibraryEvent } from "@/app/libraryEvents";
import { refreshSessionViewSubscriptions } from "@/components/layout/hooks/useSessionViewSubscription.ts";
import { useSessionAttentionNotifications } from "./useSessionAttentionNotifications";
import { useSessionReadMarker } from "./useSessionReadMarker.ts";
import { applySessionRead } from "@/app/sessionReads.ts";
import { pairedDevicesChanged } from "@/app/securityDeviceEvents.ts";
import { deviceLabel } from "@/components/settings/deviceLabel";
import type { PairedDevice } from "@/components/settings/securityApi";
import { appCopy } from "@/app/copy.ts";
import { invalidateProjectDashboard } from "./projectDashboardInvalidation.ts";
import { useProjectDashboardState } from "@/app/projectDashboardState.ts";
import { useEffect, useRef } from "react";
import { receiveAnswerDraft, abandonAnswerDrafts } from "@/app/answerDrafts";
import { createLiveEventConnection } from "./liveEventConnection.ts";
import { subscribeAgentRuntimeState } from "@/app/agentRuntime.ts";
import { chromeEnvironment } from "@/app/chromeEnvironment.ts";
import { showDesktopNotification } from "@/app/nativeNotifications.ts";
import { useButlerStore } from "@/app/store.ts";
import type { SettingsView, TimelineEvent } from "@/app/types.ts";
import {
  createLiveSessionReconciliation,
  eventSessionId,
  eventBelongsToCanonicalSessionView,
} from "./liveSessionReconciliation.ts";
import {
  applyLiveNavigationEvent,
  createLiveNavigationReconciliation,
  isProjectNavigationEvent,
} from "./liveNavigationReconciliation.ts";
import { sessionIdFromEvent } from "./liveNavigationSessionPolicy.ts";
import { settingsFromLiveEvent } from "./liveSettingsSync.ts";
import { agentWallpaperChange, notifyAgentWallpaperChange, undoWallpaperChange } from "./liveWallpaperChange.ts";
import { userWallpaperModules } from "@/app/userWallpaperModules.ts";
import { wallpaperModulesChanged } from "@/app/wallpaperModules.ts";

const DESKTOP_NOTIFICATION_RECENT_WINDOW_MS = 60_000;
const TERMINAL_TURN_STATES = new Set(["delivered", "failed", "cancelled"]);

export function useLiveSessionEvents(): void {
  useSessionAttentionNotifications();
  useSessionReadMarker();
  useEffect(subscribeNativeUpdateProgress, []);
  const activeChatId = useButlerStore((state) => state.activeChatId);
  const projectedEventCursor = useButlerStore(
    (state) => state.sessionView?.cursors.events ?? 0,
  );
  const eventCursorRef = useRef(0);
  const activeChatIdRef = useRef(activeChatId);
  const notifiedMessageIdsRef = useRef(new Set<string>());
  const notifiedTurnIdsRef = useRef(new Set<string>());

  useEffect(() => {
    activeChatIdRef.current = activeChatId;
  }, [activeChatId]);

  useEffect(() => {
    eventCursorRef.current = Math.max(
      eventCursorRef.current,
      projectedEventCursor,
    );
  }, [projectedEventCursor]);

  useEffect(() => {
    let cancelled = false;
    const reconciliation = createLiveSessionReconciliation(
      useButlerStore,
      () => activeChatIdRef.current,
    );
    const unsubscribeSessionView = useButlerStore.subscribe((state, previous) => {
      if (state.sessionView !== previous.sessionView) reconciliation.sessionViewChanged();
    });
    const navigationReconciliation = createLiveNavigationReconciliation(
      useButlerStore,
    );

    const applyEvent = (event: TimelineEvent) => {
      if (cancelled) return;
      if (receiveModelThinking(event)) return;
      reconcileModelThinking(event);
      if (receiveAnswerDraft(event)) return;
      if (event.type === "session.cleared" && typeof event.id === "number") {
        useButlerStore.getState().resetGeneralConversation(event.id);
        navigationReconciliation.requestRefresh();
        reconciliation.requestRefresh();
      }
      if (event.type === "browser.payment_confirmation_skipped" && isRecentEvent(event)) {
        notifyStatus(appCopy.interfaceDetails.paymentSkipped(String(event.payload?.site ?? ""), String(event.payload?.amount ?? "")), { id: `payment-skipped-${event.id}`, tone: "ok" });
      }
      if (event.type === "security.device_paired" && isRecentEvent(event)) {
        const device = event.payload as Pick<PairedDevice, "name" | "kind" | "origin">;
        notifyStatus(appCopy.interfaceDetails.devicePaired(deviceLabel(device)), { id: `device-paired-${event.id}` });
      }
      if (["hook.blocked", "hook.failed"].includes(event.type) && isRecentEvent(event) && !isSettingsWindow()) notifyHookBlocked(event);
      receiveUpdateProgress(event);
      publishMemoryEvent(event);
      publishChatGptEvent(event);
      publishLibraryEvent(event);
      publishConnectorEvent(event);
      publishComputerEvent(event, {
        refreshNavigation: navigationReconciliation.requestRefresh,
        recent: isRecentEvent(event),
        openSettings: async (section) => {
          await useButlerStore.getState().openSettings(section);
          return useButlerStore.getState().view.kind === "settings";
        },
      });
      publishDocumentEvent(event);
      publishSessionControlsEvent(event);
      publishCanonEvent(event);
      publishCanonGitEvent(event);
      publishCanonQueueEvent(event);
      publishCanonTrustEvent(event);
      publishPendingAsksEvent(event);
      publishBackgroundCommandsEvent(event);
      publishCanonProposalEvent(event);
      if (event.type.startsWith("authority.")) authorityPermissionsChanged();
      receiveTaskGraphEvent(event);
      receiveModelCatalogEvent(event);
      if (event.type === "security.device_paired" || event.type === "security.device_revoked") pairedDevicesChanged();
      if (event.type === "data.reset_started" && chromeEnvironment() === "browser") useButlerStore.setState({ agentNotice: "reset" });
      // Read on any device: clear the dot here and drop navigation loads from before the read.
      if (event.type === "session.read" && typeof event.payload?.session_id === "string") {
        applySessionRead(event.payload.session_id);
        navigationReconciliation.noteLiveNavigationEvent();
      }
      const dashboardState = useButlerStore.getState();
      if (dashboardState.view.kind === "project-dashboard") invalidateProjectDashboard(event, dashboardState.view.projectId, dashboardState.navigation);
      if (event.type === "stream.reconcile_required") {
        reloadModelCatalog();
        useButlerStore.getState().noteNavigationEvent();
        navigationReconciliation.noteLiveNavigationEvent();
        advanceEventCursor(eventCursorRef, event.id);
        navigationReconciliation.requestRefresh();
        reconciliation.requestRefresh(false, true);
        refreshSessionViewSubscriptions(event);
        return;
      }
      const state = useButlerStore.getState();
      const nextSettings = settingsFromLiveEvent(state.settings, event);
      // The settings screen rebases its draft on this, keeping unsaved edits.
      if (nextSettings) state.setSettings(nextSettings);
      const wallpaperChange = agentWallpaperChange(event);
      if (wallpaperChange) notifyAgentWallpaperChange(wallpaperChange, (change) => undoWallpaperChange(change, { onSettings: restoreSettings }));
      // Module files changed: reload the named ones (none named: all); a shown one hot-reloads.
      const changedModules = wallpaperModulesChanged(event);
      if (changedModules) void userWallpaperModules.refresh(changedModules.length ? changedModules : undefined);
      if (event.type === "session.permanently_deleted") {
        const deletedId = sessionIdFromEvent(event);
        if (deletedId) state.forgetDeletedSession(deletedId);
      }
      if (isProjectNavigationEvent(event)) {
        navigationReconciliation.noteLiveNavigationEvent();
        const nextNavigation = applyLiveNavigationEvent(state.navigation, event);
        if (nextNavigation !== state.navigation) {
          state.noteNavigationEvent();
          state.setNavigation(nextNavigation, { preserveOptimisticSession: false });
        } else {
          // A valid/stale/no-op live event still fences an in-flight bootstrap.
          // An absent project or absent updated row converges through the
          // bounded canonical load; stale updates for visible rows do not.
          state.noteNavigationEvent();
          const session = event.payload?.session;
          const projectId = session && typeof session === "object" && session !== null
            ? (session as { project_id?: unknown }).project_id
            : undefined;
          const sessionId = session && typeof session === "object" && session !== null
            ? (session as { id?: unknown }).id
            : undefined;
          const project = typeof projectId === "string"
            ? state.navigation.projects.find((item) => item.id === projectId)
            : undefined;
          const sessionKnown = typeof sessionId === "string" &&
            Boolean(project?.sessions?.some((item) => item.id === sessionId));
          const shouldRefresh =
            (event.type === "session.created" && !project) ||
            (event.type === "session.updated" && (!project || !sessionKnown));
          if (shouldRefresh) {
            // The bootstrap may still be empty; converge through the bounded canonical load.
            navigationReconciliation.requestRefresh();
          }
        }
      }
      if (
        event.type === "space.changed" || event.type === "session.created" ||
        event.type === "project.created" || event.type === "project.updated" ||
        event.type === "project.permanently_deleted" ||
        event.type === "turn.state_changed" || event.type === "subsession.changed" ||
        event.type.startsWith("question.") || event.type.startsWith("authority.") ||
        event.type.startsWith("worker.") || event.type.startsWith("worker_") ||
        event.type === "session_queue.changed" || event.type === "session.queue.changed" ||
        isDeliveredAssistantMessage(event) ||
        (event.type === "session.updated" && !isProjectNavigationEvent(event))
      ) {
        if (!isProjectNavigationEvent(event)) {
          state.noteNavigationEvent();
          navigationReconciliation.noteLiveNavigationEvent();
        }
        navigationReconciliation.requestRefresh();
      }
      navigationReconciliation.noteLiveEvent();
      state.applyTimelineEvents([event]);
      advanceEventCursor(eventCursorRef, event.id);
      if (!isSettingsWindow()) notifyDesktopEvent(event, notifiedMessageIdsRef, notifiedTurnIdsRef);
      const activeSessionId = activeChatIdRef.current;
      const directChildSessionIds = directStewardChildSessionIds(
        state,
        activeSessionId,
      );
      const refreshesCanonicalParent = eventBelongsToCanonicalSessionView(
        event,
        activeSessionId,
        directChildSessionIds,
      );
      refreshSessionViewSubscriptions(event);
      if (refreshesCanonicalParent) {
        // A replacement row can reuse the deleted row's cursor.
        reconciliation.requestRefresh(
          event.type === "subsession.changed",
          event.type === "outputs.changed" || event.type === "message.deleted",
        );
        if (eventSessionId(event) !== activeSessionId) {
          navigationReconciliation.requestRefresh();
        }
      }
    };

    const disconnect = createLiveEventConnection({
      cursor: () => eventCursorRef.current,
      onEvent: applyEvent,
      onLostChange: (liveConnectionLost) => {
        if (liveConnectionLost) { abandonAnswerDrafts(); abandonModelThinking(); }
        if (useButlerStore.getState().liveConnectionLost !== liveConnectionLost) {
          useButlerStore.setState({ liveConnectionLost });
          if (!liveConnectionLost && !cancelled) void refreshUpdateProgress();
        }
      },
      onRecovered: () => {
        reloadModelCatalog();
        refreshVisibleTaskGraphs();
        publishCanonTrustEvent({ type: "stream.reconcile_required" } as TimelineEvent);
        publishCanonQueueEvent({ type: "stream.reconcile_required" } as TimelineEvent);
        publishCanonProposalEvent({ type: "stream.reconcile_required" } as TimelineEvent);
        // Module changes may have been missed while disconnected.
        void userWallpaperModules.refresh();
        const view = useButlerStore.getState().view;
        if (view.kind === "project-dashboard") useProjectDashboardState.getState().invalidate(view.projectId);
        navigationReconciliation.requestRefresh();
        reconciliation.requestRefresh();
        refreshSessionViewSubscriptions();
      },
      subscribeResume: (resume) => subscribeAgentRuntimeState((state) => {
        if (state === "running") resume();
      }),
    });
    return () => {
      cancelled = true;
      disconnect();
      abandonModelThinking();
      unsubscribeSessionView();
      reconciliation.dispose();

      navigationReconciliation.dispose();
    };
  }, []);
}

/** Settings saved by an undo: merged over the current ones (the live `settings.updated` follows). */
function restoreSettings(settings: SettingsView): void {
  const state = useButlerStore.getState();
  state.setSettings({ ...state.settings, ...settings });
}

function directStewardChildSessionIds(
  state: ReturnType<typeof useButlerStore.getState>,
  parentSessionId: string,
): ReadonlySet<string> {
  const ids = new Set<string>();
  if (state.summary?.session_id !== parentSessionId) return ids;
  for (const child of state.summary?.steward_children ?? []) {
    ids.add(child.session_id);
  }
  return ids;
}

function advanceEventCursor(cursorRef: { current: number }, id?: number): void {
  const eventId = Number(id);
  if (Number.isFinite(eventId)) {
    cursorRef.current = Math.max(cursorRef.current, eventId);
  }
}

function notifyDesktopEvent(
  event: TimelineEvent,
  messageIdsRef: { current: Set<string> },
  turnIdsRef: { current: Set<string> },
): void {
  const settings = useButlerStore.getState().settings.desktop_notifications;
  if (!settings.enabled || !isRecentEvent(event)) return;
  if (
    event.type === "automation.run" &&
    ["schedule_permission_required", "schedule_signin_off", "schedule_payment_off"].includes(String(event.payload?.safe_error_code))
  ) {
    void showDesktopNotification({
      kind: "task_completion",
      title: appCopy.firstRun.product,
      body: event.payload?.safe_error_code === "schedule_signin_off" ? appCopy.automations.signinOffNotify
        : event.payload?.safe_error_code === "schedule_payment_off" ? appCopy.automations.paymentOffNotify
        : event.payload?.tainted === true
        ? `${appCopy.automations.needsPermissionNotify} ${appCopy.interfaceTemplates.approvalRequest.taintReason}`
        : appCopy.automations.needsPermissionNotify,
      sessionId: event.payload?.target_session_id,
    });
    return;
  }
  const message = event.payload?.message;
  if (
    settings.assistant_messages &&
    isDeliveredAssistantMessage(event) &&
    message?.quiet !== true &&
    message?.id &&
    !messageIdsRef.current.has(message.id)
  ) {
    messageIdsRef.current.add(message.id);
    if (message.turn_id) turnIdsRef.current.add(message.turn_id);
    void showDesktopNotification({
      kind: "assistant_message",
      title: appCopy.firstRun.product,
      body: reportBlock(message.answer_blocks)?.summary ?? (message.text || appCopy.interfaceTemplates.notificationNewMessage),
      sessionId: message.chat_id,
    });
  }
  const turn = event.payload?.turn;
  if (
    !settings.task_completions ||
    event.type !== "turn.state_changed" ||
    !turn?.id ||
    turn.quiet === true ||
    !TERMINAL_TURN_STATES.has(turn.state) ||
    turnIdsRef.current.has(turn.id)
  ) {
    return;
  }
  turnIdsRef.current.add(turn.id);
  void showDesktopNotification({
    kind: "task_completion",
    title: appCopy.firstRun.product,
    body: turnCompletionBody(turn.state, turn.safe_status_label),
    sessionId: turn.chat_id,
  });
}

/** Name the failing hook and, when applicable, what it blocked. */
function notifyHookBlocked(event: TimelineEvent): void {
  const { hook, tool } = (event.payload ?? {}) as Record<string, unknown>;
  if (typeof hook !== "string" || !hook) return;
  const copy = appCopy.settings.hooks;
  notifyStatus(event.type === "hook.failed" ? copy.failedOpen(hook) : copy.failedBlock(hook, typeof tool === "string" && tool ? appCopy.guided.tools[tool] ?? tool : copy.finishTarget), { id: "hook-blocked", tone: "error" });
}

function isRecentEvent(event: TimelineEvent): boolean {
  const createdAt = Date.parse(event.created_at ?? "");
  if (!Number.isFinite(createdAt)) return false;
  const ageMs = Date.now() - createdAt;
  return ageMs >= -5_000 && ageMs <= DESKTOP_NOTIFICATION_RECENT_WINDOW_MS;
}

function isDeliveredAssistantMessage(event: TimelineEvent): boolean {
  if (event.type !== "message.created" && event.type !== "message.updated") {
    return false;
  }
  const message = event.payload?.message;
  return Boolean(
    message?.role === "assistant" &&
    message.status !== "pending" &&
    message.status !== "streaming" &&
    message.status !== "retrying",
  );
}

function turnCompletionBody(state: string, safeStatusLabel?: string): string {
  if (safeStatusLabel?.trim()) return safeStatusLabel.trim();
  if (state === "delivered") return appCopy.interfaceTemplates.notificationCompleted;
  if (state === "failed") return appCopy.interfaceTemplates.notificationFailed;
  if (state === "cancelled") return appCopy.interfaceTemplates.notificationCancelled;
  return appCopy.interfaceTemplates.notificationUpdated;
}
