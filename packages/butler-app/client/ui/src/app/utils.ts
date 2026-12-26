import { retainAnswerBlocks } from "./stableAnswerBlocks";
import { sessionDisplayTitle } from "./sessionTitle.ts";
import { draftGroup, draftGroupId } from "./draftGroup.ts";
import { ACTIVE_TURN_STATES } from "./constants.ts";
import { reasoningEffortLabel } from "../../../../../butler-i18n/src/index.ts";
import { appCopy, getAppLocale, interfaceText } from "./copy.ts";
import {
  adaptiveShellThemeClasses,
  type AdaptiveShellTheme,
} from "../libs/design-system/blocks/AdaptiveShell/theme.ts";
import {
  progressRowFromSharedTurnEvent,
} from "../../../../../butler-progress-projection/src/index.ts";
import {
  freezeConversationActivity,
  freezeMessageActivity,
  isInternalProgressRow,
} from "./conversation-progress";
import type {
  ActiveChatView,
  AppModelSummary,
  AppView,
  ContextDetailsView,
  MessageRecord,
  ModelCatalogView,
  NavigationView,
  ProgressRow,
  ReasoningEffort,
  SettingsSectionId,
  SettingsView,
  SessionOption,
  SessionSummary,
  SessionSummaryView,
  TimelineEvent,
  TurnProgressSnapshot,
  WorkerActivitySummary,
  WorkBlockView,
} from "./types.ts";

const CLIENT_TURN_PREFIX = "client-turn-";
const MAX_TURN_PROGRESS_SNAPSHOTS = 80;
const WORK_BLOCK_MARKER_KIND = "work_block";
const TURN_ACKNOWLEDGED_EVENT_KIND = "turn.acknowledged";
const SESSION_STARTING_STATE = "session_starting";
const INACTIVE_COMPOSER_WORKER_PHASES = new Set([
  "blocked",
  "complete",
  "failed",
  "cancelled",
  "recoverable",
]);
export function clientTurnIdFromMessageId(messageId: string): string {
  return `${CLIENT_TURN_PREFIX}${messageId}`;
}

export function isClientTurnId(turnId?: string): boolean {
  return Boolean(turnId?.startsWith(CLIENT_TURN_PREFIX));
}

export function mergeSessionSummaryForPendingTurn(
  current: SessionSummaryView | null,
  incoming: SessionSummaryView,
): SessionSummaryView {
  const terminalMerged = mergeTerminalSameTurnSummary(current, incoming);
  if (terminalMerged) return terminalMerged;
  const activeMerged = mergeActiveSameTurnSummary(current, incoming);
  if (activeMerged) return activeMerged;

  const currentTurnId = current?.latest_progress?.turn_id;
  if (!isClientTurnId(currentTurnId)) return incoming;
  const currentProgress = current?.latest_progress;

  const incomingTurnId = incoming.latest_progress?.turn_id;
  const incomingState =
    incoming.turn_state ?? incoming.latest_progress?.state ?? "";
  const incomingHasActiveProgress = (
    incoming.latest_progress?.safe_progress_rows ?? []
  ).some((row) => ACTIVE_TURN_STATES.has(row.state));
  const incomingHasProgress =
    (incoming.latest_progress?.safe_progress_rows ?? []).length > 0;
  const currentUpdatedAt = timestampMs(currentProgress?.updated_at);
  const incomingUpdatedAt = timestampMs(incoming.latest_progress?.updated_at);
  const hasComparableTiming =
    currentUpdatedAt !== null && incomingUpdatedAt !== null;
  const incomingIsNewerOrSame =
    hasComparableTiming && incomingUpdatedAt >= currentUpdatedAt;
  const incomingIsActive = ACTIVE_TURN_STATES.has(incomingState);
  const incomingIsTerminal = isTerminalProgressState(incomingState);

  if (
    incomingTurnId &&
    incomingTurnId === currentTurnId &&
    (incomingIsActive || incomingIsTerminal)
  ) {
    return incoming;
  }

  if (
    incomingTurnId &&
    incomingTurnId !== currentTurnId &&
    ((incomingIsActive && (incomingHasProgress || !hasComparableTiming)) ||
      (incomingIsNewerOrSame &&
        (incomingIsActive ||
          incomingIsTerminal ||
          incomingHasActiveProgress ||
          incomingHasProgress)))
  ) {
    return incoming;
  }

  return {
    ...incoming,
    latest_progress: current?.latest_progress,
    turn_state: current?.turn_state ?? incoming.turn_state,
    latest_turn_subsession_result: undefined,
  };
}

function mergeActiveSameTurnSummary(
  current: SessionSummaryView | null,
  incoming: SessionSummaryView,
): SessionSummaryView | null {
  const currentLatest = current?.latest_progress;
  const incomingLatest = incoming.latest_progress;
  const turnId = incomingLatest?.turn_id;
  if (!currentLatest?.turn_id || !turnId || currentLatest.turn_id !== turnId) {
    return null;
  }

  const currentState = currentLatest.state ?? current?.turn_state ?? "";
  const incomingState = incomingLatest.state ?? incoming.turn_state ?? "";
  if (
    !shouldPreserveActiveSnapshotOverStaleTerminal(
      currentLatest,
      incomingLatest,
      currentState,
      incomingState,
    )
  ) {
    return null;
  }

  return {
    ...incoming,
    turn_state: currentState || current?.turn_state || incoming.turn_state,
    latest_progress: currentLatest,
  };
}

function mergeTerminalSameTurnSummary(
  current: SessionSummaryView | null,
  incoming: SessionSummaryView,
): SessionSummaryView | null {
  const currentLatest = current?.latest_progress;
  const incomingLatest = incoming.latest_progress;
  const turnId = incomingLatest?.turn_id;
  if (!currentLatest?.turn_id || !turnId || currentLatest.turn_id !== turnId) {
    return null;
  }

  const currentState = currentLatest.state ?? current?.turn_state ?? "";
  const incomingState = incomingLatest.state ?? incoming.turn_state ?? "";
  if (shouldReviveProgressForRetry(currentState, incomingState)) {
    return null;
  }
  if (shouldResetProgressForRetry(currentState, incomingState)) {
    return null;
  }
  if (
    !isTerminalProgressState(currentState) ||
    isTerminalProgressState(incomingState)
  ) {
    return null;
  }

  return {
    ...incoming,
    turn_state: currentState,
    latest_progress: {
      ...incomingLatest,
      ...currentLatest,
      turn_id: turnId,
      state: currentState,
      updated_at:
        newestTimestamp(currentLatest.updated_at, incomingLatest.updated_at) ??
        currentLatest.updated_at ??
        incomingLatest.updated_at,
      safe_progress_rows: mergeProgressRows(
        incomingLatest.safe_progress_rows ?? [],
        currentLatest.safe_progress_rows ?? [],
      ),
    },
  };
}

function timestampMs(value?: string): number | null {
  if (!value) return null;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : null;
}

export function applyTimelineEvents(
  events: TimelineEvent[],
  activeChatId: string,
  setMessages: (update: (current: MessageRecord[]) => MessageRecord[]) => void,
  setSummary?: (
    update: (current: SessionSummaryView | null) => SessionSummaryView | null,
  ) => void,
  setTurnProgress?: (
    update: (
      current: Record<string, TurnProgressSnapshot>,
    ) => Record<string, TurnProgressSnapshot>,
  ) => void,
): void {
  const patch = collectTimelineEventPatch(events, activeChatId);
  if (setSummary && patch.progressByTurn.size > 0) {
    setSummary((current) => mergeTimelineProgressIntoSummary(current, patch));
  }
  if (setTurnProgress && patch.progressByTurn.size > 0) {
    setTurnProgress((current) =>
      mergeTurnProgressBuckets(current, patch.progressByTurn),
    );
  }
  if (patch.incoming.length > 0 || patch.deletedMessageIds.size > 0) {
    setMessages((current) =>
      removeDeletedMessages(
        mergeMessages(current, patch.incoming),
        patch.deletedMessageIds,
      ),
    );
  }
}

export function applyTimelineEventsToViewState(
  events: TimelineEvent[],
  activeChatId: string,
  state: {
    messages: MessageRecord[];
    summary: SessionSummaryView | null;
    turnProgress: Record<string, TurnProgressSnapshot>;
  },
): {
  messages: MessageRecord[];
  summary: SessionSummaryView | null;
  turnProgress: Record<string, TurnProgressSnapshot>;
} {
  const patch = collectTimelineEventPatch(events, activeChatId);
  if (
    patch.incoming.length === 0 &&
    patch.progressByTurn.size === 0 &&
    patch.deletedMessageIds.size === 0
  ) {
    return state;
  }
  const summary =
    patch.progressByTurn.size > 0
      ? mergeTimelineProgressIntoSummary(state.summary, patch)
      : state.summary;
  const progressByTurn = progressBucketsForActiveClientTurn(
    patch,
    state.summary,
    summary,
  );
  const turnProgress =
    progressByTurn.size > 0
      ? pruneAcknowledgedClientTurnProgress(
          mergeTurnProgressBuckets(state.turnProgress, progressByTurn),
          state.summary,
          summary,
          patch,
        )
      : state.turnProgress;
  const mergedMessages =
    patch.incoming.length > 0
      ? mergeMessages(state.messages, patch.incoming)
      : state.messages;
  const visibleMessages = removeDeletedMessages(
    mergedMessages,
    patch.deletedMessageIds,
  );
  const prunedTurnProgress = pruneReplacedClientTurnProgress(
    turnProgress,
    visibleMessages,
  );
  const messages = freezeConversationActivity(visibleMessages, prunedTurnProgress);
  return {
    messages,
    summary,
    turnProgress: prunedTurnProgress,
  };
}

export function pruneReplacedClientTurnProgress(
  turnProgress: Record<string, TurnProgressSnapshot>,
  messages: MessageRecord[],
): Record<string, TurnProgressSnapshot> {
  let next: Record<string, TurnProgressSnapshot> | null = null;
  for (const message of messages) {
    if (!message.id || !message.turn_id || isClientTurnId(message.turn_id)) {
      continue;
    }
    const clientTurnId = clientTurnIdFromMessageId(message.id);
    if (!turnProgress[clientTurnId]) continue;
    next ??= { ...turnProgress };
    delete next[clientTurnId];
  }
  return next ?? turnProgress;
}

function pruneAcknowledgedClientTurnProgress(
  turnProgress: Record<string, TurnProgressSnapshot>,
  previousSummary: SessionSummaryView | null,
  nextSummary: SessionSummaryView | null,
  patch: TimelineEventPatch,
): Record<string, TurnProgressSnapshot> {
  const previousTurnId = previousSummary?.latest_progress?.turn_id;
  const nextTurnId = nextSummary?.latest_progress?.turn_id;
  if (
    !previousTurnId ||
    !nextTurnId ||
    !isClientTurnId(previousTurnId) ||
    isClientTurnId(nextTurnId)
  ) {
    return turnProgress;
  }
  const replacement = patch.progressByTurn.get(nextTurnId);
  if (!replacesOptimisticClientTurn(previousSummary, replacement)) {
    return turnProgress;
  }
  if (!turnProgress[previousTurnId]) return turnProgress;
  const next = { ...turnProgress };
  delete next[previousTurnId];
  return next;
}

function progressBucketsForActiveClientTurn(
  patch: TimelineEventPatch,
  previousSummary: SessionSummaryView | null,
  nextSummary: SessionSummaryView | null,
): Map<string, TimelineProgressBucket> {
  const previousLatest = previousSummary?.latest_progress;
  const previousTurnId = previousLatest?.turn_id;
  const previousState = previousLatest?.state ?? previousSummary?.turn_state;
  const nextTurnId = nextSummary?.latest_progress?.turn_id;
  if (
    !previousTurnId ||
    !isClientTurnId(previousTurnId) ||
    !previousState ||
    !ACTIVE_TURN_STATES.has(previousState)
  ) {
    return patch.progressByTurn;
  }
  const replacementTurnId =
    nextTurnId &&
    !isClientTurnId(nextTurnId) &&
    replacesOptimisticClientTurn(
      previousSummary,
      patch.progressByTurn.get(nextTurnId),
    )
      ? nextTurnId
      : undefined;

  const filtered = new Map<string, TimelineProgressBucket>();
  for (const [turnId, bucket] of patch.progressByTurn) {
    if (
      turnId === previousTurnId ||
      turnId === replacementTurnId ||
      !isActiveProgressBucket(bucket)
    ) {
      filtered.set(turnId, bucket);
    }
  }
  return filtered;
}

function isActiveProgressBucket(bucket: TimelineProgressBucket): boolean {
  if (bucket.state && !isTerminalProgressState(bucket.state)) return true;
  return bucket.rows.some((row) => !isTerminalProgressState(row.state));
}

interface TimelineProgressBucket {
  rows: ProgressRow[];
  state?: string;
  label?: string;
  reviveForRetry?: boolean;
  replacesOptimisticClientTurn?: boolean;
  subsessionResult?: SessionSummaryView["latest_turn_subsession_result"];
}

interface TimelineEventPatch {
  incoming: MessageRecord[];
  deletedMessageIds: Set<string>;
  deletedAssistantTurnIds: Set<string>;
  progressByTurn: Map<string, TimelineProgressBucket>;
  latestProgressTurnId?: string;
  unknownProgressTurn: string;
}

function collectTimelineEventPatch(
  events: TimelineEvent[],
  activeChatId: string,
): TimelineEventPatch {
  const incoming: MessageRecord[] = [];
  const deletedMessageIds = new Set<string>();
  const deletedAssistantTurnIds = new Set<string>();
  const unknownProgressTurn = "__unknown__";
  const progressByTurn = new Map<string, TimelineProgressBucket>();
  let latestProgressTurnId: string | undefined;
  const progressBucket = (turnId?: string) => {
    const key = turnId ?? latestProgressTurnId ?? unknownProgressTurn;
    let bucket = progressByTurn.get(key);
    if (!bucket) {
      bucket = { rows: [] };
      progressByTurn.set(key, bucket);
    }
    if (turnId) latestProgressTurnId = turnId;
    return bucket;
  };
  const noteProgressState = (
    turnId?: string,
    state?: string,
    label?: string,
  ) => {
    const bucket = progressBucket(turnId);
    if (
      state === "retrying" ||
      shouldReviveProgressForRetry(bucket.state ?? "", state ?? "")
    ) {
      bucket.reviveForRetry = true;
    }
    bucket.state = state ?? bucket.state;
    bucket.label = label ?? bucket.label;
  };
  const appendProgressRow = (
    row: ProgressRow,
    turnId?: string,
    state?: string,
    label?: string,
  ) => {
    if (isInternalProgressRow(row)) return;
    const bucket = progressBucket(turnId);
    bucket.rows.push(row);
    const rowState = state ?? row.state;
    bucket.state =
      rowState && !isTerminalProgressState(rowState) ? rowState : bucket.state;
    bucket.label = label ?? bucket.label;
  };
  const noteAssistantMessageTerminalState = (message: MessageRecord): void => {
    if (
      message.role !== "assistant" ||
      !message.turn_id
    ) {
      return;
    }
    if (message.status === "delivered") {
      noteProgressState(message.turn_id, "delivered");
    } else if (message.status === "failed" || message.status === "cancelled") {
      noteProgressState(message.turn_id, message.status);
    }
  };
  for (const event of events ?? []) {
    if (event.type === "message.created") {
      const message = event.payload?.message;
      if (!message || message.chat_id !== activeChatId) continue;
      incoming.push(message);
      noteAssistantMessageTerminalState(message);
      continue;
    }
    if (event.type === "message.updated") {
      const message = event.payload?.message;
      if (!message || message.chat_id !== activeChatId) continue;
      incoming.push(message);
      // A paused segment completes while its turn still awaits a decision.
      // Keep terminal inference for legacy, ordinary message updates.
      if (!event.payload?.segment_completed) noteAssistantMessageTerminalState(message);
      continue;
    }
    if (event.type === "message.deleted") {
      const chatId = event.payload?.chat_id;
      const messageId = event.payload?.message_id;
      if (chatId !== activeChatId || !messageId) continue;
      deletedMessageIds.add(messageId);
      if (
        event.payload?.role === "assistant" &&
        typeof event.payload.turn_id === "string" &&
        event.payload.turn_id
      ) {
        deletedAssistantTurnIds.add(event.payload.turn_id);
      }
      continue;
    }
    if (event.type === "turn.state_changed") {
      const turn = event.payload?.turn;
      const sessionId = event.payload?.session_id ?? turn?.chat_id;
      if (sessionId !== activeChatId) continue;
      const incomingTurnId = event.payload?.turn_id ?? turn?.id;
      noteProgressState(
        incomingTurnId,
        event.payload?.state ?? turn?.state,
        event.payload?.safe_status_label ?? turn?.safe_status_label,
      );
      const subsessionResult = turn?.execution_controls?.subsession_result;
      if (incomingTurnId && subsessionResult) {
        progressBucket(incomingTurnId).subsessionResult = subsessionResult;
      }
      continue;
    }
    if (
      event.type === "context.compaction.started" ||
      event.type === "context.compaction.completed"
    ) {
      if (event.payload?.session_id !== activeChatId) continue;
      incoming.push(systemEventMessageFromEvent(event, activeChatId));
      continue;
    }
    if (event.type === "progress.summary") {
      if (event.payload?.session_id !== activeChatId) continue;
      const row = event.payload.row;
      if (!row?.id) continue;
      appendProgressRow(row, event.payload.turn_id, row.state);
      continue;
    }
    if (event.type === "agent.turn_event") {
      const turnEvent = event.payload?.event;
      if (!turnEvent || turnEvent.sessionId !== activeChatId) continue;
      const row = progressRowFromSharedTurnEvent(turnEvent);
      if (!row) continue;
      if (turnEvent.kind === TURN_ACKNOWLEDGED_EVENT_KIND) {
        progressBucket(turnEvent.turnId).replacesOptimisticClientTurn = true;
      }
      appendProgressRow(row, turnEvent.turnId, row.state);
      continue;
    }
    if (event.type === "agent.turn_event.progress") {
      if (event.payload?.session_id !== activeChatId) continue;
      const row = event.payload.row;
      if (!row?.id) continue;
      appendProgressRow(row, event.payload.turn_id, row.state);
    }
  }
  for (const [turnId, bucket] of progressByTurn) {
    if (
      turnId !== unknownProgressTurn &&
      deletedAssistantTurnIds.has(turnId) &&
      isActiveProgressBucket(bucket)
    ) {
      bucket.reviveForRetry = true;
    }
  }
  return {
    incoming,
    deletedMessageIds,
    deletedAssistantTurnIds,
    progressByTurn,
    latestProgressTurnId,
    unknownProgressTurn,
  };
}

function mergeTimelineProgressIntoSummary(
  current: SessionSummaryView | null,
  patch: TimelineEventPatch,
): SessionSummaryView | null {
  if (!current) return current;
  const latest = current.latest_progress ?? {
    turn_id: patch.latestProgressTurnId,
    safe_progress_rows: [],
  };
  const currentTurnId = latest.turn_id;
  const currentState = latest.state ?? current.turn_state;
  const currentTurnIsActive = Boolean(
    currentTurnId && currentState && ACTIVE_TURN_STATES.has(currentState),
  );
  let selectedTurnId = patch.latestProgressTurnId;
  if (currentTurnIsActive && currentTurnId) {
    if (patch.progressByTurn.has(currentTurnId)) {
      selectedTurnId = currentTurnId;
    } else if (
      patch.latestProgressTurnId &&
      patch.latestProgressTurnId !== currentTurnId
    ) {
      const replacementTurnId = optimisticClientTurnReplacementId(
        currentTurnId,
        patch,
        current,
      );
      if (replacementTurnId) {
        selectedTurnId = replacementTurnId;
      } else {
        return current;
      }
    }
  }
  const selectedKey = selectedTurnId ?? patch.unknownProgressTurn;
  const selected = patch.progressByTurn.get(selectedKey);
  if (!selected) return current;
  const nextTurnId =
    selectedKey === patch.unknownProgressTurn ? latest.turn_id : selectedKey;
  const reviveForRetry =
    selected.reviveForRetry ||
    shouldReviveProgressForRetry(currentState ?? "", selected.state ?? "");
  const resetForRetry = shouldResetProgressForRetry(
    currentState ?? "",
    selected.state ?? "",
  );
  const turnChanged = Boolean(
    nextTurnId && latest.turn_id && nextTurnId !== latest.turn_id,
  );
  const previousRows =
    resetForRetry || turnChanged
      ? []
      : (latest.safe_progress_rows ?? []);
  const currentStateForMerge =
    resetForRetry || reviveForRetry || turnChanged ? "" : (currentState ?? "");
  const nextState = selected.state
    ? progressMergeState(currentStateForMerge, selected.state)
    : currentState;
  const mergedRows =
    selected.rows.length > 0
      ? mergeProgressRows(previousRows, selected.rows, { reviveForRetry })
      : previousRows;
  const nextRows = progressRowsForMergedTerminalState(mergedRows, nextState);
  const selectedStateWins = selected.state
    ? progressMergeState(currentStateForMerge, selected.state) === selected.state
    : false;
  return {
    ...current,
    turn_state: nextState ?? current.turn_state,
    ...(selected.subsessionResult
      ? { latest_turn_subsession_result: selected.subsessionResult }
      : {}),
    latest_progress: {
      ...(resetForRetry ? {} : latest),
      turn_id: nextTurnId ?? latest.turn_id,
      safe_progress_rows: nextRows,
      ...(nextState ? { state: nextState } : {}),
      ...(selected.label && selectedStateWins
        ? { summary: selected.label }
        : {}),
    },
  };
}

function optimisticClientTurnReplacementId(
  currentTurnId: string,
  patch: TimelineEventPatch,
  currentSummary?: SessionSummaryView | null,
): string | undefined {
  if (!isClientTurnId(currentTurnId)) return undefined;
  let replacementTurnId: string | undefined;
  for (const [turnId, bucket] of patch.progressByTurn) {
    if (
      turnId !== patch.unknownProgressTurn &&
      !isClientTurnId(turnId) &&
      replacesOptimisticClientTurn(currentSummary, bucket)
    ) {
      replacementTurnId = turnId;
    }
  }
  return replacementTurnId;
}

function replacesOptimisticClientTurn(
  previousSummary: SessionSummaryView | null | undefined,
  bucket: TimelineProgressBucket | undefined,
): boolean {
  if (!bucket) return false;
  if (bucket.replacesOptimisticClientTurn) return true;
  const previousLatest = previousSummary?.latest_progress;
  const previousTurnId = previousLatest?.turn_id;
  const previousState = previousLatest?.state ?? previousSummary?.turn_state;
  return Boolean(
    previousTurnId &&
      isClientTurnId(previousTurnId) &&
      previousState === SESSION_STARTING_STATE &&
      isActiveProgressBucket(bucket),
  );
}

function mergeTurnProgressBuckets(
  current: Record<string, TurnProgressSnapshot>,
  progressByTurn: Map<string, TimelineProgressBucket>,
): Record<string, TurnProgressSnapshot> {
  let changed = false;
  const next = { ...current };
  for (const [turnId, bucket] of progressByTurn) {
    if (!turnId || turnId === "__unknown__") continue;
    const previous = next[turnId];
    const safeRows = bucket.rows.filter((row) => !isInternalProgressRow(row));
    const reviveForRetry =
      bucket.reviveForRetry ||
      shouldReviveProgressForRetry(previous?.state ?? "", bucket.state ?? "");
    const resetForRetry = shouldResetProgressForRetry(
      previous?.state ?? "",
      bucket.state ?? "",
    );
    const previousStateForMerge =
      resetForRetry || reviveForRetry ? "" : (previous?.state ?? "");
    const previousRows = resetForRetry
      ? []
      : (previous?.safe_progress_rows ?? []);
    const mergedRows =
      safeRows.length > 0
        ? mergeProgressRows(previousRows, safeRows, { reviveForRetry })
        : previousRows;
    const nextState = bucket.state
      ? progressMergeState(previousStateForMerge, bucket.state)
      : previous?.state;
    const rows = progressRowsForMergedTerminalState(mergedRows, nextState);
    const bucketStateWins = bucket.state
      ? progressMergeState(previousStateForMerge, bucket.state) === bucket.state
      : false;
    const snapshot = {
      ...(resetForRetry ? {} : previous),
      turn_id: turnId,
      safe_progress_rows: rows,
      ...(nextState ? { state: nextState } : {}),
      ...(bucket.label && (!previous || bucketStateWins)
        ? { summary: bucket.label }
        : {}),
    };
    if (previous && turnProgressSnapshotEqual(previous, snapshot)) continue;
    next[turnId] = snapshot;
    changed = true;
  }
  return changed ? capTurnProgressSnapshots(next) : current;
}

export function mergeTurnProgressFromSummary(
  current: Record<string, TurnProgressSnapshot>,
  summary: SessionSummaryView | null | undefined,
): Record<string, TurnProgressSnapshot> {
  const latest = summary?.latest_progress;
  if (!latest?.turn_id) return current;
  const rows = (latest.safe_progress_rows ?? []).filter(
    (row) => !isInternalProgressRow(row),
  );
  const previous = current[latest.turn_id];
  const incomingState = latest.state ?? summary?.turn_state ?? "";
  if (
    previous &&
    shouldPreserveActiveSnapshotOverStaleTerminal(
      previous,
      { ...latest, turn_id: latest.turn_id, safe_progress_rows: rows },
      previous.state ?? "",
      incomingState,
    )
  ) {
    return current;
  }
  const reviveForRetry = shouldReviveProgressForRetry(
    previous?.state ?? "",
    incomingState,
  );
  const resetForRetry = shouldResetProgressForRetry(
    previous?.state ?? "",
    incomingState,
  );
  const previousStateForMerge =
    resetForRetry || reviveForRetry ? "" : (previous?.state ?? "");
  const nextState = incomingState
    ? progressMergeState(previousStateForMerge, incomingState)
    : previous?.state;
  const incomingStateWins = incomingState
    ? progressMergeState(previousStateForMerge, incomingState) === incomingState
    : true;
  const base = incomingStateWins
    ? { ...(resetForRetry ? {} : previous), ...latest }
    : { ...latest, ...(resetForRetry ? {} : previous) };
  const previousRows = resetForRetry
    ? []
    : previousRowsForAuthoritativeTodoSnapshot(
        previous?.safe_progress_rows ?? [],
        rows,
      );
  const mergedRows = mergeProgressRows(previousRows, rows, { reviveForRetry });
  const nextSnapshot = {
    ...base,
    turn_id: latest.turn_id,
    ...(nextState ? { state: nextState } : {}),
    safe_progress_rows: progressRowsForMergedTerminalState(mergedRows, nextState),
  };
  if (previous && turnProgressSnapshotEqual(previous, nextSnapshot)) {
    return current;
  }
  return capTurnProgressSnapshots({
    ...current,
    [latest.turn_id]: nextSnapshot,
  });
}

function previousRowsForAuthoritativeTodoSnapshot(
  previous: ProgressRow[],
  incoming: ProgressRow[],
): ProgressRow[] {
  const incomingTodos = incoming.filter((row) => row.kind === "todo");
  if (
    incomingTodos.length === 0 ||
    incomingTodos.some((row) => !normalizeProgressPart(row.safe_input_label))
  ) {
    return previous;
  }
  return previous.filter((row) => row.kind !== "todo");
}

export function activeTurnProgressSnapshot(
  summary: SessionSummaryView | null | undefined,
  turnProgress: Record<string, TurnProgressSnapshot> | null | undefined,
): TurnProgressSnapshot | null {
  const activeSnapshots = Object.entries(turnProgress ?? {})
    .map(([turnId, snapshot], index) => ({
      index,
      turnId,
      snapshot: { ...snapshot, turn_id: snapshot.turn_id ?? turnId },
    }))
    .filter(({ snapshot }) => isActiveTurnProgressSnapshot(snapshot))
    .sort((left, right) => {
      const leftTime = turnProgressSnapshotActivityMs(left.snapshot);
      const rightTime = turnProgressSnapshotActivityMs(right.snapshot);
      if (leftTime !== rightTime) return leftTime - rightTime;
      const leftClient = isClientTurnId(left.turnId) ? 0 : 1;
      const rightClient = isClientTurnId(right.turnId) ? 0 : 1;
      if (leftClient !== rightClient) return leftClient - rightClient;
      return left.index - right.index;
    });
  const latestActive = activeSnapshots.at(-1)?.snapshot;
  if (latestActive) return latestActive;

  const latest = summary?.latest_progress;
  const state = latest?.state ?? summary?.turn_state ?? "";
  if (latest?.turn_id && state && ACTIVE_TURN_STATES.has(state)) {
    return {
      ...latest,
      state,
      safe_progress_rows: latest.safe_progress_rows ?? [],
    };
  }
  return null;
}

export function isActiveTurnProgressSnapshot(snapshot: TurnProgressSnapshot): boolean {
  const state = snapshot.state ?? "";
  if (state.length > 0) return !isTerminalProgressState(state);
  return (snapshot.safe_progress_rows ?? []).some(
    (row) => !isTerminalProgressState(row.state),
  );
}

function turnProgressSnapshotActivityMs(
  snapshot: TurnProgressSnapshot,
): number {
  const times = [
    timestampMs(snapshot.updated_at),
    ...(snapshot.safe_progress_rows ?? []).map((row) =>
      timestampMs(row.created_at),
    ),
  ].filter((value): value is number => value !== null);
  return times.length > 0 ? Math.max(...times) : 0;
}

export function mergeTurnProgressSnapshotMap(
  current: Record<string, TurnProgressSnapshot>,
  incoming: Record<string, TurnProgressSnapshot> | null | undefined,
): Record<string, TurnProgressSnapshot> {
  const entries = Object.entries(incoming ?? {});
  if (entries.length === 0) return current;
  let changed = false;
  const next = { ...current };
  for (const [turnId, snapshot] of entries) {
    if (!turnId) continue;
    const previous = next[turnId];
    const safeIncomingRows = (snapshot.safe_progress_rows ?? []).filter(
      (row) => !isInternalProgressRow(row),
    );
    const incomingSnapshot = {
      ...snapshot,
      turn_id: snapshot.turn_id ?? turnId,
      safe_progress_rows: safeIncomingRows,
    };
    if (!previous) {
      next[turnId] = incomingSnapshot;
      changed = true;
      continue;
    }
    const incomingState = snapshot.state ?? "";
    if (
      shouldPreserveActiveSnapshotOverStaleTerminal(
        previous,
        incomingSnapshot,
        previous.state ?? "",
        incomingState,
      )
    ) {
      continue;
    }
    const reviveForRetry = shouldReviveProgressForRetry(
      previous.state ?? "",
      incomingState,
    );
    const resetForRetry = shouldResetProgressForRetry(
      previous.state ?? "",
      incomingState,
    );
    const previousStateForMerge =
      resetForRetry || reviveForRetry ? "" : (previous.state ?? "");
    const nextState = incomingState
      ? progressMergeState(previousStateForMerge, incomingState)
      : previous.state;
    const incomingStateWins = incomingState
      ? progressMergeState(previousStateForMerge, incomingState) ===
        incomingState
      : false;
    const base = incomingStateWins
      ? { ...(resetForRetry ? {} : previous), ...snapshot }
      : { ...snapshot, ...(resetForRetry ? {} : previous) };
    const nextUpdatedAt =
      newestTimestamp(previous.updated_at, snapshot.updated_at) ??
      base.updated_at;
    const nextSnapshot = {
      ...base,
      turn_id: turnId,
      ...(nextState ? { state: nextState } : {}),
      ...(nextUpdatedAt ? { updated_at: nextUpdatedAt } : {}),
      safe_progress_rows: mergeProgressRows(
        resetForRetry ? [] : (previous.safe_progress_rows ?? []),
        safeIncomingRows,
        { reviveForRetry },
      ),
    };
    if (turnProgressSnapshotEqual(previous, nextSnapshot)) continue;
    next[turnId] = nextSnapshot;
    changed = true;
  }
  return changed ? capTurnProgressSnapshots(next) : current;
}

function newestTimestamp(left?: string, right?: string): string | undefined {
  if (!left) return right;
  if (!right) return left;
  const leftMs = timestampMs(left);
  const rightMs = timestampMs(right);
  if (leftMs === null || rightMs === null) {
    return right.localeCompare(left) >= 0 ? right : left;
  }
  return rightMs >= leftMs ? right : left;
}

function capTurnProgressSnapshots(
  snapshots: Record<string, TurnProgressSnapshot>,
): Record<string, TurnProgressSnapshot> {
  const entries = Object.entries(snapshots);
  if (entries.length <= MAX_TURN_PROGRESS_SNAPSHOTS) return snapshots;
  const ranked = entries
    .map(([turnId, snapshot], index) => ({
      turnId,
      snapshot,
      index,
      updatedAt:
        snapshot.updated_at ??
        snapshot.safe_progress_rows.at(-1)?.created_at ??
        "",
    }))
    .sort(
      (left, right) =>
        left.updatedAt.localeCompare(right.updatedAt) ||
        left.index - right.index,
    )
    .slice(-MAX_TURN_PROGRESS_SNAPSHOTS);
  return Object.fromEntries(
    ranked.map((entry) => [entry.turnId, entry.snapshot]),
  );
}

/** Terminal failure rows carry the server-selected retry action. */
export function isRetryableFailureMessage(
  message: Pick<MessageRecord, "retryable" | "retry_mode" | "retry_with_current_controls">,
): boolean {
  return message.retryable === true && Boolean(message.retry_mode);
}

/** The server also offers fresh controls for a resumable runtime fault. */
export function canRetryWithCurrentControls(
  message: Pick<MessageRecord, "retryable" | "retry_mode" | "retry_with_current_controls">,
): boolean {
  return message.retryable === true && message.retry_with_current_controls === true;
}

export function isAssistantFailureNoticeMessage(
  message: Pick<MessageRecord, "role" | "status" | "safe_error_code">,
): boolean {
  return message.role === "assistant" &&
    message.status === "failed" &&
    Boolean(message.safe_error_code);
}

function systemEventMessageFromEvent(
  event: TimelineEvent,
  activeChatId: string,
): MessageRecord {
  const compacting = event.type === "context.compaction.started";
  const createdAt = event.created_at ?? new Date().toISOString();
  return {
    id: `system-${event.type}-${event.id ?? createdAt}`,
    chat_id: activeChatId,
    role: "system_event",
    system_event_kind: compacting ? "context.compaction.started" : "context.compaction.completed",
    text: compacting
      ? appCopy.interfaceFeedback.compacting
      : appCopy.interfaceFeedback.compacted,
    status: compacting ? "streaming" : "delivered",
    retryable: false,
    cursor: Number(event.id ?? 0) + 0.25,
    created_at: createdAt,
    updated_at: createdAt,
  };
}

function removeDeletedMessages(
  messages: MessageRecord[],
  deletedMessageIds: Set<string>,
): MessageRecord[] {
  if (deletedMessageIds.size === 0) return messages;
  const filtered = messages.filter((message) => !deletedMessageIds.has(message.id));
  return filtered.length === messages.length ? messages : filtered;
}

export function mergeMessages(
  current: MessageRecord[],
  incoming: MessageRecord[],
): MessageRecord[] {
  const byId = new Map<string, MessageRecord>();
  for (const message of current) byId.set(message.id, message);
  for (const message of incoming) {
    if (!message?.id) continue;
    const previous = byId.get(message.id);
    byId.set(
      message.id,
      previous ? mergeMessageRecord(previous, message) : message,
    );
  }
  const merged = [...byId.values()].sort(
    (left, right) => messageCursor(left) - messageCursor(right),
  );
  return messageArrayReferencesEqual(current, merged) ? current : merged;
}

const derivedRecords = new WeakMap<MessageRecord, {
  notice: MessageRecord | undefined;
  superseded: boolean;
  record: MessageRecord;
}>();

export function collapseAssistantAttempts(
  messages: MessageRecord[],
): MessageRecord[] {
  const latestByTurn = new Map<string, MessageRecord>();
  for (const message of messages) {
    if (message.role === "user" || !message.turn_id) continue;
    const previous = latestByTurn.get(message.turn_id);
    if (!previous || messageCursor(message) >= messageCursor(previous)) {
      latestByTurn.set(message.turn_id, message);
    }
  }
  // The input already has transcript order, including form answers inserted
  // by decision time. Their synthetic rows have no durable message cursor.
  const partialByTurn = new Map<string, MessageRecord>();
  for (const message of messages) {
    if (message.role === "assistant" && message.incomplete === true && message.turn_id) {
      partialByTurn.set(message.turn_id, message);
    }
  }
  const laterUserTurns = new Set<string>();
  const retriedTurns = new Set<string>();
  const supersededFailures = new Set<MessageRecord>();
  for (let index = messages.length - 1; index >= 0; index--) {
    const message = messages[index]!;
    const turnId = message.turn_id;
    if (!turnId) continue;
    if (message.role === "user") {
      laterUserTurns.add(turnId);
      continue;
    }
    if (isAssistantFailureNoticeMessage(message) &&
      (laterUserTurns.size > (laterUserTurns.has(turnId) ? 1 : 0) || retriedTurns.has(turnId))) {
      supersededFailures.add(message);
    }
    if (message.retries_turn_id) retriedTurns.add(message.retries_turn_id);
  }
  return messages.filter(message => {
    if (isAssistantFailureNoticeMessage(message) && message.turn_id && partialByTurn.has(message.turn_id)) return false;
    return message.role === "user" || !message.turn_id || message.status === "delivered" || message.incomplete === true
      || latestByTurn.get(message.turn_id)?.id === message.id;
  }).map(message => {
    const failure = message.turn_id ? latestByTurn.get(message.turn_id) : undefined;
    const notice = failure && isAssistantFailureNoticeMessage(failure) && partialByTurn.get(message.turn_id!) === message
      ? failure : undefined;
    const superseded = supersededFailures.has(notice ?? message);
    if (!notice && !superseded) return message;

    const cached = derivedRecords.get(message);
    if (cached && cached.notice === notice && cached.superseded === superseded) return cached.record;

    const record: MessageRecord = notice
      ? { ...message, failure_notice: superseded ? { ...notice, superseded: true } : notice }
      : { ...message, superseded: true };
    derivedRecords.set(message, { notice, superseded, record });
    return record;
  });
}

function messageCursor(message: MessageRecord): number {
  const cursor = Number(message.cursor ?? 0);
  return Number.isFinite(cursor) ? cursor : 0;
}

function mergeMessageRecord(
  previous: MessageRecord,
  incoming: MessageRecord,
): MessageRecord {
  if (isStaleMessageRecord(previous, incoming)) return previous;
  let next = retainAnswerBlocks(previous, incoming);
  if (previous.work_blocks?.length && !next.work_blocks) {
    next = { ...next, work_blocks: previous.work_blocks };
  }
  // Only a session view brings anchors: a plain message update keeps the ones it had.
  if (previous.canon_proposals && !next.canon_proposals) {
    next = { ...next, canon_proposals: previous.canon_proposals };
  }
  if (previous.turn_activity_rows?.length && !next.turn_activity_rows) {
    next = {
      ...next,
      turn_activity_rows: previous.turn_activity_rows,
    };
  }
  const sanitized = freezeMessageActivity(next, undefined);
  return messageRecordEqual(previous, sanitized) ? previous : sanitized;
}

const LIVE_MESSAGE_STATUSES = new Set(["pending", "thinking", "streaming", "retrying"]);

/**
 * A snapshot requested while a reply streamed can resolve after the final
 * message event: its copy of the same id is older (earlier `updated_at`, or a
 * live status at the same instant) and must not roll the settled message back.
 * Only assistant records qualify: their timestamps are all gateway-issued,
 * while optimistic user rows carry the client clock.
 */
function isStaleMessageRecord(
  previous: MessageRecord,
  incoming: MessageRecord,
): boolean {
  if (previous.role !== "assistant" || incoming.role !== "assistant") return false;
  const previousAt = Date.parse(previous.updated_at ?? "");
  const incomingAt = Date.parse(incoming.updated_at ?? "");
  if (!Number.isFinite(previousAt) || !Number.isFinite(incomingAt)) return false;
  if (incomingAt < previousAt) return true;
  return (
    incomingAt === previousAt &&
    LIVE_MESSAGE_STATUSES.has(incoming.status ?? "") &&
    !LIVE_MESSAGE_STATUSES.has(previous.status ?? "")
  );
}

function mergeProgressRows(
  current: ProgressRow[],
  incoming: ProgressRow[],
  options: { reviveForRetry?: boolean } = {},
): ProgressRow[] {
  const byKey = new Map<string, ProgressRow>();
  for (const row of current) {
    byKey.set(progressRowDirectMergeKey(row), row);
  }
  for (const row of incoming) {
    const directKey = progressRowDirectMergeKey(row);
    let key = directKey;
    const sameToolKey = row.tool_call_id
      ? findProgressRowKey(
          byKey,
          (candidate) => candidate.tool_call_id === row.tool_call_id,
        )
      : null;
    if (sameToolKey) {
      key = sameToolKey;
    } else if (row.tool_call_id && !byKey.has(directKey)) {
      const legacyCandidates = findProgressRowKeys(
        byKey,
        (candidate) =>
          !candidate.tool_call_id &&
          !isTerminalProgressState(candidate.state) &&
          progressRowsSemanticallyMatch(candidate, row),
      );
      if (legacyCandidates.length === 1) key = legacyCandidates[0]!;
    } else if (!row.tool_call_id && !isTerminalProgressState(row.state)) {
      const toolCandidates = findProgressRowKeys(
        byKey,
        (candidate) =>
          Boolean(candidate.tool_call_id) &&
          progressRowsSemanticallyMatch(candidate, row),
      );
      if (toolCandidates.length === 1) key = toolCandidates[0]!;
    }
    const previous = byKey.get(key);
    byKey.set(
      key,
      previous ? mergeProgressRow(previous, row, options) : row,
    );
  }
  const merged = [...byKey.values()];
  return progressRowArrayReferencesEqual(current, merged) ? current : merged;
}

function findProgressRowKey(
  rows: Map<string, ProgressRow>,
  predicate: (row: ProgressRow) => boolean,
): string | null {
  for (const [key, row] of rows) {
    if (predicate(row)) return key;
  }
  return null;
}

function findProgressRowKeys(
  rows: Map<string, ProgressRow>,
  predicate: (row: ProgressRow) => boolean,
): string[] {
  const matches: string[] = [];
  for (const [key, row] of rows) {
    if (predicate(row)) matches.push(key);
  }
  return matches;
}

function progressRowDirectMergeKey(row: ProgressRow): string {
  if (row.kind === WORK_BLOCK_MARKER_KIND && row.work_block_id)
    return `work-event:${row.id}`;
  const todoKey = todoProgressMergeKey(row);
  if (todoKey) return `todo:${todoKey}`;
  if (row.tool_call_id) return `tool:${row.tool_call_id}`;
  const semanticKey = progressRowSemanticMergeKey(row);
  if (semanticKey) return `activity:${semanticKey}:row:${row.id}`;
  return `row:${row.id}`;
}

function progressRowSemanticMergeKey(row: ProgressRow): string | null {
  if (row.kind === "message" || row.kind === "system") return null;
  const todoKey = todoProgressMergeKey(row);
  if (todoKey) return `todo:${todoKey}`;
  const semanticParts = [
    row.kind ?? "",
    row.safe_tool_name ?? "",
    row.safe_input_label ?? "",
    row.safe_label,
  ].map((part) => part.trim().toLowerCase());
  return row.safe_label ? semanticParts.join(":") : null;
}

function todoProgressMergeKey(row: ProgressRow): string | null {
  if (row.kind !== "todo") return null;
  const stableId = normalizeProgressPart(row.safe_input_label ?? row.id);
  return stableId ? `id:${stableId}` : null;
}

function progressRowsSemanticallyMatch(
  left: ProgressRow,
  right: ProgressRow,
): boolean {
  if (left.kind === "message" || left.kind === "system") return false;
  if (right.kind === "message" || right.kind === "system") return false;
  if (left.kind !== right.kind) return false;
  if (!progressRowsHaveCompatibleEvidence(left, right)) return false;
  const leftExact = progressRowSemanticMergeKey(left);
  const rightExact = progressRowSemanticMergeKey(right);
  if (leftExact && rightExact && leftExact === rightExact) return true;

  const leftLabel = normalizeProgressPart(left.safe_label);
  const rightLabel = normalizeProgressPart(right.safe_label);
  if (leftLabel && leftLabel === rightLabel) {
    const leftTool = normalizeProgressPart(left.safe_tool_name);
    const rightTool = normalizeProgressPart(right.safe_tool_name);
    const leftInput = normalizeProgressPart(left.safe_input_label);
    const rightInput = normalizeProgressPart(right.safe_input_label);
    const toolsCompatible = !leftTool || !rightTool || leftTool === rightTool;
    const inputsCompatible =
      !leftInput || !rightInput || leftInput === rightInput;
    return toolsCompatible && inputsCompatible;
  }

  const leftTool = normalizeProgressPart(left.safe_tool_name);
  const rightTool = normalizeProgressPart(right.safe_tool_name);
  const leftInput = normalizeProgressPart(left.safe_input_label);
  const rightInput = normalizeProgressPart(right.safe_input_label);
  return Boolean(
    leftTool &&
    rightTool &&
    leftInput &&
    rightInput &&
    leftTool === rightTool &&
    leftInput === rightInput,
  );
}

function progressRowsHaveCompatibleEvidence(
  left: ProgressRow,
  right: ProgressRow,
): boolean {
  if (
    left.semantic_block_id &&
    right.semantic_block_id &&
    left.semantic_block_id !== right.semantic_block_id
  )
    return false;
  if (
    left.work_block_id &&
    right.work_block_id &&
    left.work_block_id !== right.work_block_id
  )
    return false;
  if (
    !progressDetailRowsCompatible(left.safe_detail_rows, right.safe_detail_rows)
  )
    return false;
  if (left.safe_path_labels?.length && right.safe_path_labels?.length) {
    const rightPaths = new Set(
      right.safe_path_labels.map(normalizeProgressPart),
    );
    return left.safe_path_labels.some((pathLabel) =>
      rightPaths.has(normalizeProgressPart(pathLabel)),
    );
  }
  return true;
}

function progressDetailRowsCompatible(
  leftRows?: ProgressRow["safe_detail_rows"],
  rightRows?: ProgressRow["safe_detail_rows"],
): boolean {
  if (!leftRows?.length || !rightRows?.length) return true;
  const rightById = new Map(rightRows.map((row) => [row.id, row]));
  for (const leftRow of leftRows) {
    const rightRow = rightById.get(leftRow.id);
    if (!rightRow) continue;
    const leftValue = normalizeProgressPart(leftRow.safe_value);
    const rightValue = normalizeProgressPart(rightRow.safe_value);
    if (leftValue && rightValue && leftValue !== rightValue) return false;
  }
  return true;
}

function normalizeProgressPart(value?: string): string {
  return (value ?? "").trim().toLowerCase();
}

function mergeProgressRow(
  current: ProgressRow,
  incoming: ProgressRow,
  options: { reviveForRetry?: boolean } = {},
): ProgressRow {
  if (isCanonicalWorkTaskRow(current) && isCanonicalWorkTaskRow(incoming)) {
    const next = {
      ...current,
      ...incoming,
      created_at: current.created_at,
      safe_order: minimumOptionalNumber(current.safe_order, incoming.safe_order),
    };
    return progressRowEqual(current, next) ? current : next;
  }
  const mergedState = progressMergeRowState(current, incoming, options);
  const incomingWins = mergedState === incoming.state;
  const base = incomingWins
    ? { ...current, ...incoming }
    : { ...incoming, ...current };
  const next = {
    ...base,
    state: mergedState,
    safe_label: base.safe_label || current.safe_label || incoming.safe_label,
    safe_tool_name:
      base.safe_tool_name ?? current.safe_tool_name ?? incoming.safe_tool_name,
    safe_input_label:
      base.safe_input_label ??
      current.safe_input_label ??
      incoming.safe_input_label,
    safe_detail_rows:
      base.safe_detail_rows ??
      current.safe_detail_rows ??
      incoming.safe_detail_rows,
    safe_order:
      current.kind === "todo" && incoming.kind === "todo"
        ? minimumOptionalNumber(current.safe_order, incoming.safe_order)
        : base.safe_order ?? current.safe_order ?? incoming.safe_order,
    safe_path_labels:
      base.safe_path_labels ??
      current.safe_path_labels ??
      incoming.safe_path_labels,
    tool_call_id:
      base.tool_call_id ?? current.tool_call_id ?? incoming.tool_call_id,
    tool_result_id:
      base.tool_result_id ?? current.tool_result_id ?? incoming.tool_result_id,
    tool_result_byte_length:
      base.tool_result_byte_length ??
      current.tool_result_byte_length ??
      incoming.tool_result_byte_length,
    turn_event_sequence: minimumOptionalNumber(
      current.turn_event_sequence,
      incoming.turn_event_sequence,
    ),
    work_contract_id:
      base.work_contract_id ?? current.work_contract_id ?? incoming.work_contract_id,
    work_stream_id:
      base.work_stream_id ?? current.work_stream_id ?? incoming.work_stream_id,
    semantic_block_id:
      base.semantic_block_id ?? current.semantic_block_id ?? incoming.semantic_block_id,
    work_block_id:
      base.work_block_id ?? current.work_block_id ?? incoming.work_block_id,
    work_block_label:
      base.work_block_label ??
      current.work_block_label ??
      incoming.work_block_label,
    work_block_phase:
      base.work_block_phase ??
      current.work_block_phase ??
      incoming.work_block_phase,
    work_block_sequence:
      base.work_block_sequence ??
      current.work_block_sequence ??
      incoming.work_block_sequence,
    work_decision_id:
      base.work_decision_id ??
      current.work_decision_id ??
      incoming.work_decision_id,
    work_decision_title:
      base.work_decision_title ??
      current.work_decision_title ??
      incoming.work_decision_title,
    created_at: current.created_at ?? incoming.created_at,
  };
  return progressRowEqual(current, next) ? current : next;
}

function isCanonicalWorkTaskRow(row: ProgressRow): boolean {
  return row.kind === "todo" && row.bridge_phase === "btcc_work_ledger";
}

function minimumOptionalNumber(
  left: number | undefined,
  right: number | undefined,
): number | undefined {
  if (left === undefined) return right;
  if (right === undefined) return left;
  return Math.min(left, right);
}

function progressMergeRowState(
  current: ProgressRow,
  incoming: ProgressRow,
  options: { reviveForRetry?: boolean },
): string {
  if (
    options.reviveForRetry &&
    current.state === "failed" &&
    !isTerminalProgressState(incoming.state)
  ) {
    return incoming.state;
  }
  return progressMergeState(current.state, incoming.state);
}

function messageRecordEqual(
  left: MessageRecord,
  right: MessageRecord,
): boolean {
  return (
    left.id === right.id &&
    left.chat_id === right.chat_id &&
    left.turn_id === right.turn_id &&
    left.model_ref === right.model_ref &&
    left.role === right.role &&
    left.text === right.text &&
    JSON.stringify(left.initiated) === JSON.stringify(right.initiated) &&
    left.retries_turn_id === right.retries_turn_id &&
    left.status === right.status &&
    left.delivery_state === right.delivery_state &&
    stringArrayEqual(left.limitation_codes ?? [], right.limitation_codes ?? []) &&
    stringArrayEqual(left.limitations ?? [], right.limitations ?? []) &&
    left.retryable === right.retryable &&
    left.cursor === right.cursor &&
    left.created_at === right.created_at &&
    left.updated_at === right.updated_at &&
    JSON.stringify(left.answer_blocks ?? []) === JSON.stringify(right.answer_blocks ?? []) &&
    JSON.stringify(left.plan_document) === JSON.stringify(right.plan_document) &&
    JSON.stringify(left.plan_proposal) === JSON.stringify(right.plan_proposal) &&
    JSON.stringify(left.canon_proposals) === JSON.stringify(right.canon_proposals) &&
    workBlockArrayEqual(left.work_blocks ?? [], right.work_blocks ?? []) &&
    progressRowArrayEqual(
      left.turn_activity_rows ?? [],
      right.turn_activity_rows ?? [],
    ) &&
    JSON.stringify(left.attachments ?? []) ===
      JSON.stringify(right.attachments ?? []) &&
    JSON.stringify(left.artifacts ?? []) ===
      JSON.stringify(right.artifacts ?? [])
  );
}

function messageArrayReferencesEqual(
  left: MessageRecord[],
  right: MessageRecord[],
): boolean {
  return (
    left.length === right.length &&
    left.every((item, index) => item === right[index])
  );
}

function turnProgressSnapshotEqual(
  left: TurnProgressSnapshot,
  right: TurnProgressSnapshot,
): boolean {
  return (
    left.turn_id === right.turn_id &&
    left.started_at === right.started_at &&
    left.summary === right.summary &&
    left.updated_at === right.updated_at &&
    left.state === right.state &&
    left.delivery_state === right.delivery_state &&
    stringArrayEqual(left.limitation_codes ?? [], right.limitation_codes ?? []) &&
    stringArrayEqual(left.limitations ?? [], right.limitations ?? []) &&
    progressRowArrayEqual(
      left.safe_progress_rows ?? [],
      right.safe_progress_rows ?? [],
    )
  );
}

function progressRowArrayReferencesEqual(
  left: ProgressRow[],
  right: ProgressRow[],
): boolean {
  return (
    left.length === right.length &&
    left.every((item, index) => item === right[index])
  );
}

function stringArrayEqual(left: string[], right: string[]): boolean {
  return (
    left.length === right.length &&
    left.every((item, index) => item === right[index])
  );
}

function progressRowArrayEqual(
  left: ProgressRow[],
  right: ProgressRow[],
): boolean {
  return (
    left.length === right.length &&
    left.every((item, index) => progressRowEqual(item, right[index]!))
  );
}

function workBlockArrayEqual(
  left: WorkBlockView[],
  right: WorkBlockView[],
): boolean {
  return (
    left.length === right.length &&
    left.every((item, index) => workBlockEqual(item, right[index]!))
  );
}

function workBlockEqual(left: WorkBlockView, right: WorkBlockView): boolean {
  return (
    left.id === right.id &&
    left.label === right.label &&
    left.state === right.state &&
    left.decision_title === right.decision_title &&
    left.decision_summary === right.decision_summary &&
    left.decision_rationale === right.decision_rationale &&
    left.decision_next_step === right.decision_next_step &&
    left.decision_source === right.decision_source &&
    left.created_at === right.created_at &&
    progressRowArrayEqual(left.rows ?? [], right.rows ?? []) &&
    JSON.stringify(left.decision_evidence_refs ?? []) ===
      JSON.stringify(right.decision_evidence_refs ?? [])
  );
}

function progressRowEqual(left: ProgressRow, right: ProgressRow): boolean {
  return (
    left.id === right.id &&
    left.kind === right.kind &&
    left.state === right.state &&
    left.safe_label === right.safe_label &&
    left.safe_tool_name === right.safe_tool_name &&
    left.safe_input_label === right.safe_input_label &&
    left.safe_order === right.safe_order &&
    left.turn_event_sequence === right.turn_event_sequence &&
    left.tool_call_id === right.tool_call_id &&
    left.tool_result_id === right.tool_result_id &&
    left.tool_result_byte_length === right.tool_result_byte_length &&
    left.work_contract_id === right.work_contract_id &&
    left.work_stream_id === right.work_stream_id &&
    left.semantic_block_id === right.semantic_block_id &&
    left.work_block_id === right.work_block_id &&
    left.work_block_label === right.work_block_label &&
    left.work_block_phase === right.work_block_phase &&
    left.work_block_sequence === right.work_block_sequence &&
    left.work_decision_id === right.work_decision_id &&
    left.work_decision_title === right.work_decision_title &&
    left.work_decision_summary === right.work_decision_summary &&
    left.work_decision_rationale === right.work_decision_rationale &&
    left.work_decision_next_step === right.work_decision_next_step &&
    left.work_decision_source === right.work_decision_source &&
    left.created_at === right.created_at &&
    JSON.stringify(left.work_decision_evidence_refs ?? []) ===
      JSON.stringify(right.work_decision_evidence_refs ?? []) &&
    JSON.stringify(left.safe_path_labels ?? []) ===
      JSON.stringify(right.safe_path_labels ?? []) &&
    JSON.stringify(left.safe_detail_rows ?? []) ===
      JSON.stringify(right.safe_detail_rows ?? [])
  );
}

function progressMergeState(current: string, incoming: string): string {
  if (isTerminalProgressState(incoming)) return incoming;
  if (shouldResetProgressForRetry(current, incoming)) return incoming;
  if (shouldReviveProgressForRetry(current, incoming)) return incoming;
  if (isTerminalProgressState(current)) return current;
  // Waiting is a resumable Turn state, not lower-priority progress.
  if (incoming === "waiting_for_form" || current === "waiting_for_form") return incoming;
  return progressStateRank(incoming) >= progressStateRank(current)
    ? incoming
    : current;
}

function progressRowsForMergedTerminalState(
  rows: ProgressRow[],
  state?: string,
): ProgressRow[] {
  if (!isDeliveredProgressState(state)) return rows;
  const filtered = rows.filter((row) => !supersededTerminalFailureProgressRow(row));
  return filtered.length === rows.length ? rows : filtered;
}

function supersededTerminalFailureProgressRow(row: ProgressRow): boolean {
  return row.kind === "turn" && row.state === "failed";
}

function shouldResetProgressForRetry(_current: string, _incoming: string): boolean {
  return false;
}

function shouldReviveProgressForRetry(current: string, incoming: string): boolean {
  return current === "failed" && incoming === "retrying";
}

function shouldPreserveActiveSnapshotOverStaleTerminal(
  current: TurnProgressSnapshot,
  incoming: TurnProgressSnapshot,
  currentState: string,
  incomingState: string,
): boolean {
  if (
    !current.turn_id ||
    !incoming.turn_id ||
    current.turn_id !== incoming.turn_id
  ) {
    return false;
  }
  if (!currentState || isTerminalProgressState(currentState)) return false;
  if (incomingState !== "failed" && incomingState !== "cancelled") return false;
  const currentActivityMs = turnProgressSnapshotActivityMs(current);
  const incomingActivityMs = turnProgressSnapshotActivityMs(incoming);
  return (
    currentActivityMs > 0 &&
    incomingActivityMs > 0 &&
    incomingActivityMs < currentActivityMs
  );
}

export function isTerminalProgressState(state: string): boolean {
  return (
    state === "failed" ||
    state === "cancelled" ||
    state === "delivered" ||
    state === "complete" ||
    state === "completed" ||
    state === "stopped"
  );
}

function isDeliveredProgressState(state?: string): boolean {
  return state === "delivered" || state === "complete" || state === "completed";
}

function progressStateRank(state: string): number {
  if (state === "failed" || state === "cancelled") return 4;
  if (state === "delivered" || state === "complete" || state === "completed")
    return 3;
  if (state === "running" || state === "streaming") return 2;
  if (state === "thinking" || state === "accepted") return 1;
  return 0;
}

export function activeChatFromNavigation(
  navigation: NavigationView,
  activeChatId: string,
  fallbackTitle?: string,
): ActiveChatView {
  const draft = parseDraftChatId(activeChatId);
  const groupId = draftGroupId(activeChatId);
  if (groupId) {
    const group = draftGroup(navigation, groupId);
    const projectName = group?.projectName;
    return {
      title: projectName ? appCopy.interfaceTemplates.projectHomeTitle(projectName) : appCopy.interfaceTemplates.homeTitle,
      shortTitle: projectName ? appCopy.interfaceFeedback.newProjectChat : appCopy.interfaceFeedback.newChat,
      project: projectName ?? "",
      location: group?.location,
    };
  }
  if (draft.kind === "chat") {
    return {
      title: appCopy.interfaceTemplates.homeTitle,
      shortTitle: appCopy.interfaceFeedback.newChat,
      project: "",
    };
  }
  if (draft.kind === "project") {
    const project = (navigation.projects ?? []).find(
      (item) => item.id === draft.projectId,
    );
    const projectName = project?.display_name ?? appCopy.briefing.projectMoment;
    return {
      title: appCopy.interfaceTemplates.projectHomeTitle(projectName),
      shortTitle: appCopy.interfaceFeedback.newProjectChat,
      project: projectName,
    };
  }
  for (const chat of navigation.chats ?? []) {
    if (chat.id === activeChatId) {
      return {
        title: sessionDisplayTitle(chat) || appCopy.interfaceFeedback.newChat,
        shortTitle: sessionDisplayTitle(chat) || appCopy.interfaceFeedback.newChat,
        project: "",
      };
    }
  }
  for (const project of navigation.projects ?? []) {
    const session = (project.sessions ?? []).find(
      (item) => item.id === activeChatId,
    );
    if (session) {
      return {
        title: sessionDisplayTitle(session) || appCopy.interfaceFeedback.projectChat,
        shortTitle: sessionDisplayTitle(session) || appCopy.interfaceFeedback.projectChat,
        project: project.display_name,
      };
    }
  }
  return {
    title: fallbackTitle || appCopy.interfaceTemplates.homeTitle,
    shortTitle: fallbackTitle || appCopy.interfaceFeedback.newChat,
    project: "",
  };
}

export function sessionFromNavigation(
  navigation: NavigationView,
  sessionId: string,
): SessionSummary | null {
  for (const chat of navigation.chats ?? []) {
    if (chat.id === sessionId) return chat;
  }
  for (const project of navigation.projects ?? []) {
    const session = (project.sessions ?? []).find(
      (item) => item.id === sessionId,
    );
    if (session) return session;
  }
  return null;
}

export function activeTitleForView(
  view: AppView,
  activeChat: ActiveChatView,
): { title: string; subtitle?: string } {
  if (view.kind === "history") return { title: appCopy.browser.history.title };
  if (view.kind === "browser") return { title: appCopy.browser.title };
  if (view.kind === "library") return { title: appCopy.browser.library };
  if (view.kind === "settings") return { title: appCopy.settings.title };
  if (view.kind === "automations" || view.kind === "automation-detail")
    return { title: appCopy.automations.title };
  if (view.kind === "plan-overview") return { title: appCopy.canon.overview };
  if (view.kind === "project-dashboard")
    return { title: appCopy.sidebar.projectDashboard };
  return { title: activeChat.shortTitle, subtitle: activeChat.location ?? activeChat.project };
}

export function isDraftChatId(value: string): boolean {
  return value === "draft:chat" || value?.startsWith("draft:project:") || Boolean(draftGroupId(value));
}

export function parseDraftChatId(value: string): {
  kind?: "chat" | "project";
  projectId?: string;
} {
  if (value?.startsWith("draft:project:")) {
    return { kind: "project", projectId: value.slice("draft:project:".length) };
  }
  if (value === "draft:chat") return { kind: "chat" };
  return {};
}

/** The session a draft creates: its kind, project and sidebar group. */
export function draftSessionTarget(
  navigation: NavigationView,
  value: string,
): { kind?: "chat" | "project"; projectId?: string; groupId?: string } {
  const groupId = draftGroupId(value);
  if (!groupId) return parseDraftChatId(value);
  const projectId = draftGroup(navigation, groupId)?.projectId;
  return { kind: projectId ? "project" : "chat", projectId, groupId };
}

export function projectDraftId(projectId: string): string {
  return `draft:project:${projectId}`;
}

export function titleFromPrompt(text: string): string {
  const firstLine = text.trim().split(/\r?\n/u)[0] ?? "";
  const collapsed = firstLine.replace(/\s+/gu, " ").trim();
  if (!collapsed) return appCopy.interfaceFeedback.newChat;
  return collapsed.length > 48 ? `${collapsed.slice(0, 45)}...` : collapsed;
}

export function allSessionsFromNavigation(
  navigation: NavigationView,
): SessionOption[] {
  const chatSessions = (navigation.chats ?? []).map((chat) => ({
    id: chat.id,
    label: sessionDisplayTitle(chat),
  }));
  const projectSessions = (navigation.projects ?? []).flatMap((project) =>
    (project.sessions ?? []).map((session) => ({
      id: session.id,
      label: `${project.display_name} / ${sessionDisplayTitle(session)}`,
    })),
  );
  return [...chatSessions, ...projectSessions];
}

export function runtimeModels(
  modelCatalog: ModelCatalogView,
): AppModelSummary[] {
  if (modelCatalog?.registered_models?.length) {
    const registered = modelCatalog.registered_models.filter(
      (model) => model.runtime_supported === true && model.availability === "ready",
    );
    return registered;
  }
  const models = modelCatalog?.models ?? [];
  const supported = models.filter((model) => model.runtime_supported === true && model.availability === "ready");
  return supported;
}

export function systemPrefersDark(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-color-scheme: dark)").matches
  );
}

export function resolveAppearanceTheme(
  theme: SettingsView["appearance_theme"] | null | undefined,
  prefersDark = systemPrefersDark(),
): "dark" | "light" {
  if (theme === "dark") return "dark";
  if (theme === "light") return "light";
  return prefersDark ? "dark" : "light";
}

export function appShellTheme(
  settings: SettingsView,
  prefersDark?: boolean,
): AdaptiveShellTheme {
  return {
    appearance: resolveAppearanceTheme(settings?.appearance_theme, prefersDark),
    sidebar: settings?.translucent_sidebar === false ? "solid" : "translucent",
    // The shell retains its legacy tone hint; Wallpaper owns the riso source.
    mainScreen: settings?.main_screen_theme === "riso" ? "none" : settings?.main_screen_theme ?? "none",
  };
}

export function appThemeClasses(
  settings: SettingsView,
  prefersDark?: boolean,
): string {
  return adaptiveShellThemeClasses(appShellTheme(settings, prefersDark));
}

export function normalizeSettingsSectionId(value: unknown): SettingsSectionId {
  const section = String(value ?? "general").toLocaleLowerCase("en-US");
  if (section === "account") return "account";
  if (section === "devices") return "devices";
  if (section === "computers") return "computers";
  if (section === "memory") return "memory";
  if (section === "updates") return "updates";
  if (section === "connections") return "connections";
  if (section.includes("default-permission") || section.includes("access-mode") || section.includes("기본 권한")) return "general";
  if (["browser", "브라우저", "sign-in", "signin", "signins", "로그인", "browser-import"].some(value => section.includes(value))) return "browser";
  if (["remote", "원격", "pairing", "pair-device", "기기 연결", "휴대폰", "phone"].some(value => section.includes(value))) return "devices";
  if (["ssh", "computer", "컴퓨터", "environment", "실행 환경"].some(value => section.includes(value))) return "computers";
  if (section.includes("security") || section.includes("보안") || section.includes("개인정보") || section.includes("진단") || section.includes("권한") || section.includes("access")) return "security";
  if (
    section === "logs" ||
    section.includes("developer-log") ||
    section.includes("log") ||
    section.includes("로그")
  )
    return "logs";
  if (section.includes("appearance")) return "appearance";
  if (section.includes("server") || section.includes("bridge")) return "server";
  if (section === "hooks" || section === "훅") return "hooks";
  if (section.includes("mcp")) return "mcp";
  if (section.includes("skill")) return "skills";
  // Backup, cleanup and worker models live on the Models page (the
  // short-lived "helpers" page id included).
  if (
    section.includes("helper") ||
    section.includes("worker") ||
    section.includes("backup") ||
    section.includes("fallback")
  )
    return "models";
  if (
    section.includes("usage") ||
    section.includes("metrics") ||
    section.includes("사용량")
  )
    return "usage";
  if (section.includes("model")) return "models";
  if (
    section.includes("about") ||
    section.includes("info") ||
    section.includes("정보")
  )
    return "about";
  if (section.includes("persona") || section.includes("personal"))
    return "personalization";
  if (section.includes("archive")) return "archives";
  if (
    section.includes("system") ||
    section.includes("event") ||
    section.includes("scheduler") ||
    section.includes("consolidation")
  )
    return "system";
  if (
    section.includes("privacy") ||
    section.includes("data") ||
    section.includes("diagnostic")
  )
    return "security";
  return "general";
}

export function relativeAge(value: string | null | undefined): string {
  const timestamp = Date.parse(value ?? "");
  if (!Number.isFinite(timestamp)) return "";
  const seconds = Math.max(0, Math.floor((Date.now() - timestamp) / 1000));
  return appCopy.interfaceTemplates.relativeAge(seconds);
}

export function contextTooltip(context?: ContextDetailsView | null): string {
  if (!context) return appCopy.interfaceFeedback.noContext;
  return `${Math.round(context.used_tokens / 1000)}k / ${Math.round(context.budget_tokens / 1000)}k`;
}

export function modelDisplayName(model?: AppModelSummary | null): string {
  if (model?.external_cli && model.display_name) {
    return appCopy.composer.externalModel(model.display_name);
  }
  return model?.display_name ?? model?.model_id ?? appCopy.interfaceFeedback.model;
}

function formatTokenWindowCount(tokens: number): string {
  if (tokens >= 1_000_000) {
    return `${Number((tokens / 1_000_000).toFixed(2))}M`;
  }
  return `${Math.round(tokens / 1000)}k`;
}

export function tokenWindowLabel(tokens?: number): string {
  if (typeof tokens !== "number" || !Number.isFinite(tokens)) return appCopy.interfaceFeedback.contextUnknown;
  return `${formatTokenWindowCount(tokens)} API context`;
}

export function externalTokenWindowLabel(tokens?: number): string {
  if (typeof tokens !== "number" || !Number.isFinite(tokens)) return appCopy.interfaceFeedback.contextUnknown;
  return appCopy.composer.externalContext(formatTokenWindowCount(tokens));
}

export function reasoningLabel(value: ReasoningEffort | string): string {
  return reasoningEffortLabel(value, getAppLocale());
}

export function reasoningOptionLabel(
  model: AppModelSummary | undefined,
  value: ReasoningEffort,
): string {
  if (model?.provider_id === "local" && value !== "none") {
    const ratio = model.local_reasoning_budget_ratio;
    if (typeof ratio === "number" && Number.isFinite(ratio) && ratio > 0) {
      return `${Math.round(Math.max(0, Math.min(1, ratio)) * 100)}%`;
    }
    const budget = model.reasoning_budget_tokens?.[value];
    if (typeof budget === "number" && Number.isFinite(budget) && budget > 0) {
      return formatReasoningTokens(budget);
    }
  }
  return reasoningLabel(value);
}

export function reasoningBudgetSummary(
  model: AppModelSummary | undefined,
  value: ReasoningEffort,
): string {
  if (value === "none") return reasoningLabel(value);
  if (model?.provider_id === "local") return reasoningOptionLabel(model, value);
  const budget = model?.reasoning_budget_tokens?.[value];
  if (typeof budget === "number" && Number.isFinite(budget) && budget > 0) {
    return formatReasoningTokens(budget);
  }
  return reasoningLabel(value);
}

function formatReasoningTokens(tokens: number): string {
  if (tokens < 1000) return String(Math.round(tokens));
  const value = tokens / 1000;
  return `${value < 10 && !Number.isInteger(value) ? value.toFixed(1) : Math.round(value)}k`;
}

export function phaseLabel(value: string): string {
  if (value === "orienting") return appCopy.interfaceFeedback.thinking;
  if (value === "planning") return appCopy.interfaceFeedback.planning;
  if (value === "inspecting") return appCopy.interfaceFeedback.inspecting;
  if (value === "executing") return appCopy.interfaceFeedback.executing;
  if (value === "verifying") return appCopy.interfaceFeedback.verifying;
  if (value === "committing") return appCopy.interfaceFeedback.committing;
  if (value === "consolidating") return appCopy.interfaceFeedback.consolidating;
  if (value === "reporting") return appCopy.interfaceFeedback.reporting;
  if (value === "complete") return appCopy.interfaceFeedback.complete;
  if (value === "recoverable") return appCopy.interfaceFeedback.recoverable;
  return value ? value[0].toUpperCase() + value.slice(1) : "Worker";
}

export interface WorkerActivityGroup {
  id: string;
  parent?: WorkerActivitySummary;
  workers: WorkerActivitySummary[];
}

export function isPlannedWorkerActivity(
  worker: WorkerActivitySummary,
): boolean {
  return (
    worker.activity_kind === "planned" ||
    worker.task_id?.startsWith("planned-") === true ||
    /^planned\b/iu.test(workerActivityDisplayName(worker))
  );
}

export function workerActivityDisplayName(worker: WorkerActivitySummary): string {
  const ordinal = worker.worker_ordinal_label?.trim();
  const label = worker.worker_label.trim();
  return (
    worker.worker_display_name?.trim() ||
    (isGenericWorkerLabel(label) ? ordinal : label) ||
    ordinal ||
    "Worker"
  );
}

function isGenericWorkerLabel(label: string): boolean {
  return /^worker$/iu.test(label);
}

export function groupWorkerActivities(
  workers: WorkerActivitySummary[],
): WorkerActivityGroup[] {
  const parentKeys = new Set(
    workers
      .filter(isPlannedWorkerActivity)
      .map((worker) => worker.task_id ?? worker.orchestration_id)
      .filter((key): key is string => Boolean(key)),
  );
  const childrenByParent = new Map<string, WorkerActivitySummary[]>();
  for (const worker of workers) {
    if (isPlannedWorkerActivity(worker) || !worker.orchestration_id) continue;
    const children = childrenByParent.get(worker.orchestration_id) ?? [];
    children.push(worker);
    childrenByParent.set(worker.orchestration_id, children);
  }

  const groups: WorkerActivityGroup[] = [];
  for (const worker of workers) {
    if (isPlannedWorkerActivity(worker)) {
      const key = worker.task_id ?? worker.orchestration_id ?? worker.worker_id;
      const children = childrenByParent.get(key) ?? [];
      groups.push({
        id: `group-${key}`,
        parent: worker,
        workers: children,
      });
      continue;
    }
    if (worker.orchestration_id && parentKeys.has(worker.orchestration_id)) {
      continue;
    }
    groups.push({
      id: `group-${worker.worker_id}`,
      workers: [worker],
    });
  }
  return groups;
}

export function workerActivityStatusLine(
  worker: WorkerActivitySummary,
): string {
  const planned = isPlannedWorkerActivity(worker);
  const statusLine = interfaceText(worker.status_reference, worker.status_line).trim();
  const currentTitle = interfaceText(worker.current_activity_reference, worker.current_activity_title ?? "").trim();
  if (worker.terminal || worker.phase === "recoverable" || worker.phase === "blocked")
    return statusLine || currentTitle || phaseLabel(worker.phase);
  if (!planned && currentTitle) return currentTitle;
  return currentTitle || statusLine || phaseLabel(worker.phase);
}

export function workerActivityDescription(
  worker: WorkerActivitySummary,
): string {
  return isPlannedWorkerActivity(worker)
    ? worker.objective
    : workerActivityCollapsedAction(worker);
}

export function workerActivityMeta(
  worker: WorkerActivitySummary,
): string | null {
  const phase = phaseLabel(worker.semantic_phase ?? worker.phase);
  const action = worker.action_kind?.trim();
  return action ? `${phase} · ${action}` : phase;
}

export function workerActivityCollapsedSummaryLine(
  worker: WorkerActivitySummary,
): string {
  const label = workerActivityDisplayName(worker);
  const phase = phaseLabel(worker.semantic_phase ?? worker.phase);
  const action = worker.action_kind?.trim();
  const meta = action ? `${phase}/${action}` : phase;
  return `${label} ${meta}: ${workerActivityCollapsedAction(worker)}`;
}

function workerActivityCollapsedAction(worker: WorkerActivitySummary): string {
  const currentTitle = interfaceText(worker.current_activity_reference, worker.current_activity_title ?? "").trim();
  if (currentTitle) return currentTitle;
  const statusLine = interfaceText(worker.status_reference, worker.status_line).trim();
  if (statusLine) return stripWorkerPhasePrefix(statusLine, worker.phase);
  return phaseLabel(worker.phase);
}

function stripWorkerPhasePrefix(
  statusLine: string,
  phase: WorkerActivitySummary["phase"],
): string {
  const prefix = `${phaseLabel(phase)}:`;
  return statusLine
    .toLocaleLowerCase("en-US")
    .startsWith(prefix.toLocaleLowerCase("en-US"))
    ? statusLine.slice(prefix.length).trim()
    : statusLine;
}

export function isWorkerVisibleInComposer(
  worker: WorkerActivitySummary,
  _now = Date.now(),
): boolean {
  const phase = worker.semantic_phase ?? worker.phase;
  return !worker.terminal && !INACTIVE_COMPOSER_WORKER_PHASES.has(phase);
}

export function shouldShowTurnActivity(input: {
  activeTurn: boolean;
  hasTodoProgress: boolean;
  isSending: boolean;
  timelineProgressRowCount: number;
  turnState?: string;
}): boolean {
  if (
    input.activeTurn &&
    !input.isSending &&
    input.timelineProgressRowCount === 0 &&
    !input.hasTodoProgress &&
    isInternalContinuationTurnState(input.turnState)
  ) {
    return false;
  }
  return (
    (input.isSending || input.activeTurn) &&
    (!input.hasTodoProgress || input.timelineProgressRowCount > 0)
  );
}

function isInternalContinuationTurnState(state?: string): boolean {
  return state === "retrying" || state === "waiting_for_tool";
}

export function isWorkerCancellable(worker: WorkerActivitySummary): boolean {
  return !worker.terminal && worker.supported_controls.includes("cancel");
}

export function firstCancellableWorker(
  workers: WorkerActivitySummary[] | null | undefined,
  now = Date.now(),
): WorkerActivitySummary | null {
  return (
    workers?.find(
      (worker) =>
        isWorkerCancellable(worker) && isWorkerVisibleInComposer(worker, now),
    ) ?? null
  );
}

export function hasFollowableWorkerActivity(
  workers: WorkerActivitySummary[] | null | undefined,
  now = Date.now(),
): boolean {
  return Boolean(
    workers?.some((worker) => isWorkerVisibleInComposer(worker, now)),
  );
}
