import type { TimelineEvent } from "@/app/types.ts";

const SESSION_VIEW_REFRESH_INTERVAL_MS = 1_000;

const SESSION_VIEW_REFRESH_EVENT_TYPES = new Set([
  "subsession.changed",
  "question.answered",
  "message.created",
  "message.updated",
  "message.deleted",
  "outputs.changed",
  "pending_asks.changed",
  "turn.state_changed",
  "turn.progress",
  "turn.queued",
  "turn.queue_failed",
  "agent.turn_event",
  "agent.turn_event.progress",
  "progress.summary",
  "session.controls_updated",
  "session.control.updated",
  "session_queue.changed",
  "session.queue.changed",
]);

interface SessionViewState {
  activeChatId: string;
  sessionView?: {
    session_id?: string;
  } | null;
  refreshSessionView: (
    sessionId: string,
    options?: { isCurrent?: () => boolean; snapshot?: boolean },
  ) => Promise<unknown>;
}

interface ReconciliationStore {
  getState: () => SessionViewState;
}

export interface LiveSessionReconciliation {
  requestRefresh(immediate?: boolean, snapshot?: boolean): void;
  sessionViewChanged(): void;
  dispose(): void;
}

export function createLiveSessionReconciliation(
  store: ReconciliationStore,
  sessionId: () => string,
): LiveSessionReconciliation {
  let disposed = false;
  let refreshTimer: ReturnType<typeof setTimeout> | undefined;
  let refreshInFlight = false;
  let refreshDirty = false;
  let lastRefreshStartedAt = Number.NEGATIVE_INFINITY;
  let refreshRequestToken = 0;
  let urgent = false;
  let snapshotPending = false;
  let pendingSessionId: string | undefined;

  const isCurrentSession = () => {
    const state = store.getState();
    const currentSessionId = sessionId();
    return !disposed &&
      state.activeChatId === currentSessionId &&
      state.sessionView?.session_id === currentSessionId;
  };

  const refreshWhenDue = () => {
    refreshTimer = undefined;
    if (!isCurrentSession()) {
      refreshDirty = false;
      return;
    }
    if (refreshInFlight) {
      refreshDirty = true;
      return;
    }
    const remainingMs = Math.max(
      0,
      urgent ? 0 : lastRefreshStartedAt + SESSION_VIEW_REFRESH_INTERVAL_MS - Date.now(),
    );
    if (remainingMs > 0) {
      refreshTimer = setTimeout(refreshWhenDue, remainingMs);
      return;
    }

    const currentSessionId = sessionId();
    refreshDirty = false;
    urgent = false;
    const startedRefreshToken = ++refreshRequestToken;
    refreshInFlight = true;
    lastRefreshStartedAt = Date.now();
    const snapshot = snapshotPending;
    snapshotPending = false;
    Promise.resolve()
      .then(
        () =>
          store.getState().refreshSessionView(currentSessionId, {
            ...(snapshot ? { snapshot: true } : {}),
            isCurrent: () =>
              !disposed &&
              startedRefreshToken === refreshRequestToken &&
              isCurrentSession(),
          }),
      )
      .catch(() => false)
      .finally(() => {
        refreshInFlight = false;
        if (
          disposed ||
          startedRefreshToken !== refreshRequestToken ||
          !isCurrentSession()
        ) {
          refreshDirty = false;
          return;
        }
        if (refreshDirty) {
          refreshWhenDue();
        }
      });
  };

  const requestRefresh = (immediate = false, snapshot = false) => {
    if (!isCurrentSession()) {
      if (!disposed && store.getState().activeChatId === sessionId()) {
        pendingSessionId = sessionId();
        snapshotPending ||= snapshot;
      }
      return;
    }
    refreshDirty = true;
    urgent ||= immediate;
    snapshotPending ||= snapshot;
    if (immediate && refreshTimer) {
      clearTimeout(refreshTimer);
      refreshTimer = undefined;
    }
    if (refreshInFlight || refreshTimer) return;
    refreshWhenDue();
  };

  return {
    requestRefresh,
    sessionViewChanged() {
      if (pendingSessionId === undefined) return;
      if (pendingSessionId !== sessionId()) {
        pendingSessionId = undefined;
        snapshotPending = false;
        return;
      }
      if (isCurrentSession()) {
        pendingSessionId = undefined;
        requestRefresh(true);
      }
    },
    dispose() {
      disposed = true;
      pendingSessionId = undefined;
      refreshRequestToken += 1;
      refreshDirty = false;
      if (refreshTimer) clearTimeout(refreshTimer);
      refreshTimer = undefined;
    },
  };
}

export function isSessionViewRefreshEvent(event: TimelineEvent): boolean {
  return SESSION_VIEW_REFRESH_EVENT_TYPES.has(event.type) ||
    event.type.startsWith("turn.progress.") ||
    event.type.startsWith("session.control") ||
    event.type.startsWith("session_queue.") ||
    event.type.startsWith("session.queue.") ||
    event.type.startsWith("worker.") ||
    event.type.startsWith("worker_");
}

/**
 * Child activity is projected through the parent SessionView. A child event
 * therefore refreshes the canonical parent when the relation is already
 * present in navigation or the active summary; it never becomes a second
 * client-side session authority.
 */
export function eventBelongsToCanonicalSessionView(
  event: TimelineEvent,
  activeSessionId: string,
  directChildSessionIds: ReadonlySet<string> = new Set(),
): boolean {
  if (!isSessionViewRefreshEvent(event)) return false;
  const eventId = eventSessionId(event);
  return eventId === activeSessionId ||
    (eventId !== undefined && directChildSessionIds.has(eventId));
}

export function eventSessionId(event: TimelineEvent): string | undefined {
  const payload = event.payload;
  if (
    event.type === "agent.turn_event" ||
    event.type === "agent.turn_event.progress" ||
    event.type === "progress.summary"
  ) {
    return payload?.session_id;
  }
  return payload?.chat_id ??
    payload?.session_id ??
    payload?.turn?.chat_id ??
    payload?.message?.chat_id;
}
