import { openDocument } from "../components/documents/documentApi";
import { openSettingsWindow } from "./settingsWindow.ts";
import { withCanonProposals } from "../components/conversation/canonProposalMessages.ts";
import { initialDocumentView, persistDocumentView } from "./documentRoute";
import { reconcileAnswerDrafts } from "./answerDrafts";
import { retainAnswerBlocks } from "./stableAnswerBlocks";
import { generalChatCleared } from "./generalChatEvents";
import { create } from "zustand";
import { markComputerUnreachable } from "./computerEvents";
import { leaveCanonEditor } from "./canonEditGuard.ts";
import { useProjectDashboardState } from "./projectDashboardState.ts";
import { useFileViewerState } from "./fileViewerState.ts";
import { mergeSessionViewWindow } from "./sessionViewWindow.ts";
import { chromeEnvironment } from "./chromeEnvironment.ts";
import {
  currentAdaptiveMode,
  restoreAdaptivePanelState,
} from "../libs/design-system/responsive.ts";
import {
  api,
  type ProjectFolderSelection,
} from "./api.ts";
import { appCopy, setAppCopyLanguage } from "./copy.ts";
import {
  ACTIVE_TURN_STATES,
  EMPTY_MODEL_CATALOG,
  EMPTY_NAVIGATION,
} from "./constants.ts";
import { notifyError } from "./notifications.ts";
import { requestPlanProposalAccept } from "./planProposal.ts";
import {
  messageListCursor,
  messageListSyncCursor,
  readCachedMessageListSync,
  readCachedMessageList,
  writeCachedMessageList,
  clearCachedMessageList,
} from "./messageCache.ts";
import { APP_CACHE_BUDGET, cacheEntryBytes } from "./cacheBudget.ts";
import {
  readCachedSettings,
  settingsWithDefaults,
  writeCachedSettings,
} from "./settingsCache.ts";
import { browserRandomId } from "./id.ts";
import type { AgentNotice } from "./agentRuntime.ts";
import {
  type OptimisticSessionStart,
  findSessionSummary,
  messagesWithChatId,
  navigationReplacingOptimisticSession,
  navigationWithSessionSummary,
  navigationWithOptimisticSession,
  navigationWithoutOptimisticSession,
  optimisticSessionId,
  draftSessionControls,
  summaryWithSessionId,
} from "./optimisticSession.ts";
import {
  freshAppUiPanelState,
  type AppUiStateSnapshot,
} from "./appUiStateCache.ts";
import { normalizeApprovalSummary } from "./approvalRequest.ts";
import {
  learnProjectWorkspaceKinds,
  readCachedProjectWorkspaceKinds,
  reportedGitRepo,
  resolveGitProject,
  writeCachedProjectWorkspaceKinds,
  type ProjectWorkspaceKinds,
} from "./projectWorkspaceKinds.ts";
import {
  DEFAULT_LEFT_PANEL_WIDTH,
} from "./panelSizing.ts";
import type {
  AppView,
  AuthorityDecisionTransportView,
  AuthorityApprovalCard,
  AuthorityApprovalProjection,
  AuthorityRequestsTransportView,
  CommandPaletteResult,
  ComposerControls,
  MessageListView,
  MessageRecord,
  ModelCatalogView,
  ModelCatalogState,
  NavigationView,
  ProjectDashboardDocument,
  ProjectSummary,
  QueuedMessageRecord,
  SessionArtifactSummary,
  SessionQueueView,
  SessionSummary,
  SessionSummaryView,
  SessionView,
  SettingsSectionId,
  SettingsView,
  StatusPill,
  TimelineEvent,
  TurnProgressSnapshot,
  Updater,
} from "./types.ts";
import {
  activeChatFromNavigation,
  activeTitleForView,
  applyTimelineEventsToViewState,
  clientTurnIdFromMessageId,
  isWorkerVisibleInComposer,
  isDraftChatId,
  mergeSessionSummaryForPendingTurn,
  mergeTurnProgressFromSummary,
  mergeTurnProgressSnapshotMap,
  mergeMessages,
  normalizeSettingsSectionId,
  draftSessionTarget,
  pruneReplacedClientTurnProgress,
  projectDraftId,
  titleFromPrompt,
  runtimeModels,
} from "./utils.ts";
import { groupDraftId } from "./draftGroup.ts";
import {
  freezeConversationActivity as freezeMessageWorkBlocks,
  freezeMessageActivity as freezeMessageWorkBlocksForRecord,
} from "./conversation-progress";
import { isServerBackedSessionId } from "./sessionIds.ts";
import { pruneStaleServerTurnProgress, turnProgressOf } from "./turnProgress.ts";
import { finishVisibleCancellation } from "./cancellation/finish-visible-cancellation.ts";

type ProjectAction = "rename" | "pin" | "archive" | "delete";
type SessionAction = "rename" | "archive";

export interface SessionViewRefreshOptions {
  isCurrent?: () => boolean;
  snapshot?: boolean;
}

export interface NavigationSetOptions {
  preserveOptimisticSession?: boolean;
  requestGeneration?: number;
}

export interface ButlerStore {
  leftOpen: boolean;
  sessionInfoOpen: boolean;
  /** A new conversation whose pane stays closed until the user opens it (carried to the session its first send creates). Cleared by openSession. */
  sessionInfoHeldChat: string | null;
  taskGraphEnabled: boolean;
  leftPanelWidth: number;
  sidebarChatsCollapsed: boolean;
  sidebarProjectsCollapsed: boolean;
  sidebarCollapsedProjectIds: string[];
  view: AppView;
  settingsReturnView: AppView;
  activeChatId: string;
  activeChatTitle?: string;
  navigation: NavigationView;
  /** False until the first navigation response (or its unavailable fallback) is applied. */
  navigationLoaded: boolean;
  navigationGeneration: number;
  messages: MessageRecord[];
  sessionView: SessionView | null;
  sessionViews: Record<string, SessionView>;
  /** Git or plain folder, per project, learned from its session views (fallback for older agents). */
  projectWorkspaceKinds: ProjectWorkspaceKinds;
  /** `git.is_repo`, per project, from a dashboard loaded after the last project list that reported `git`. */
  projectDashboardGit: Readonly<Record<string, boolean>>;
  observerSessionId: string | null;
  observerTargetTurnId: string | null;
  observerHistory: Array<{ sessionId: string; targetTurnId: string | null }>;
  messageLoadPending: boolean;
  optimisticSessionStart: OptimisticSessionStart | null;
  pendingProjectDocumentAttachment: {
    projectId: string;
    document: ProjectDashboardDocument;
  } | null;
  sessionMessageViews: Record<string, MessageListView>;
  summary: SessionSummaryView | null;
  turnProgress: Record<string, TurnProgressSnapshot>;
  sessionQueue: QueuedMessageRecord[];
  authorityApprovals: AuthorityApprovalProjection | null;
  settings: SettingsView;
  modelCatalog: ModelCatalogView;
  modelCatalogState: ModelCatalogState;
  status: StatusPill;
  isSending: boolean;
  sendingChatId: string | null;
  sendingOperations: Record<string, string>;
  retryingTurnId: string | null;
  creatingProject: boolean;
  projectCreateDialogOpen: boolean;
  commandOpen: boolean;
  liveConnectionLost: boolean;
  /** Set while the Agent is intentionally stopped, restarting externally, or that restart failed. */
  agentNotice: AgentNotice | null;
  renameProject: ProjectSummary | null;
  renameSession: SessionSummary | null;
  setLeftOpen: (value: Updater<boolean>) => void;
  /** Opens a file in a conversation's file viewer (the right slot): the active one unless `session` names another. */
  openArtifact: (artifact: SessionArtifactSummary, session?: string) => void;
  setLeftPanelWidth: (leftPanelWidth: number) => void;
  setSidebarChatsCollapsed: (value: Updater<boolean>) => void;
  setSidebarProjectsCollapsed: (value: Updater<boolean>) => void;
  setSidebarCollapsedProjectIds: (projectIds: Updater<string[]>) => void;
  hydrateUiState: (uiState: AppUiStateSnapshot) => void;
  hydrateFreshUiState: () => void;
  setView: (view: AppView) => void;
  openSettings: (section?: SettingsSectionId | string) => void;
  closeSettings: () => void;
  setActiveChatId: (activeChatId: string) => void;
  noteNavigationEvent: () => void;
  setNavigation: (
    navigation: NavigationView,
    options?: NavigationSetOptions,
  ) => void;
  setMessages: (messages: Updater<MessageRecord[]>) => void;
  setMessageListView: (view: MessageListView) => void;
  setSessionView: (view: SessionView) => void;
  setProjectDashboardGit: (projectId: string, git: ProjectSummary["git"]) => void;
  openSessionObserver: (sessionId: string, targetTurnId?: string) => void;
  goBackSessionObserver: () => void;
  closeSessionObserver: () => void;
  setSummary: (summary: Updater<SessionSummaryView | null>) => void;
  setTurnProgress: (
    turnProgress: Updater<Record<string, TurnProgressSnapshot>>,
  ) => void;
  applyTimelineEvents: (events: TimelineEvent[]) => void;
  setSettings: (settings: SettingsView) => void;
  setModelCatalog: (modelCatalog: ModelCatalogView) => void;
  setModelCatalogState: (modelCatalogState: ModelCatalogState) => void;
  setStatus: (status: Updater<StatusPill>) => void;
  setIsSending: (isSending: boolean) => void;
  setRetryingTurnId: (retryingTurnId: string | null) => void;
  setCreatingProject: (creatingProject: boolean) => void;
  setProjectCreateDialogOpen: (open: boolean) => void;
  setCommandOpen: (commandOpen: boolean) => void;
  setRenameProject: (renameProject: ProjectSummary | null) => void;
  setRenameSession: (renameSession: SessionSummary | null) => void;
  openSession: (chatId: string, sessionTitle?: string) => void;
  openNewChat: () => void;
  openNewProjectChat: (projectId: string) => void;
  openNewGroupChat: (groupId: string) => void;
  startProjectChatWithDocument: (
    projectId: string,
    document: ProjectDashboardDocument,
  ) => void;
  clearPendingProjectDocumentAttachment: () => void;
  openProjectDashboard: (projectId: string) => void;
  refreshNavigation: (options?: SessionViewRefreshOptions) => Promise<boolean>;
  refreshSessionView: (
    chatId?: string,
    options?: SessionViewRefreshOptions,
  ) => Promise<boolean>;
  refreshSessionObserver: (
    sessionId?: string,
    options?: SessionViewRefreshOptions,
  ) => Promise<boolean>;
  cancelObservedSteward: (relationId: string) => Promise<boolean>;
  /** Resumes a paused subtask of `parentSessionId` (the open chat by default). */
  resumeObservedSteward: (relationId: string, parentSessionId?: string) => Promise<boolean>;
  reloadMessages: (chatId?: string) => Promise<void>;
  refreshSessionSummary: (chatId?: string) => Promise<void>;
  acceptPlanProposal: (sessionId: string, messageId: string, controls: Pick<ComposerControls, "model" | "reasoningEffort">) => Promise<void>;
  sendMessage: (text: string, controls?: ComposerControls) => Promise<void>;
  refreshSessionQueue: (chatId?: string) => Promise<void>;
  refreshAuthorityApprovals: (sessionId?: string) => Promise<boolean>;
  allowAuthorityRequest: (
    requestRef: string,
    sessionId?: string,
    scope?: "once" | "conversation" | "site" | "always",
  ) => Promise<boolean>;
  revokeConversationPermission: (grantRef: string, sessionId?: string) => Promise<boolean>;
  denyAuthorityRequest: (
    requestRef: string,
    sessionId?: string,
    options?: { scope: "always" },
  ) => Promise<boolean>;
  modifyAuthorityRequest: (
    requestRef: string,
    alternative: string,
    sessionId?: string,
  ) => Promise<boolean>;
  queueMessage: (text: string, controls?: ComposerControls) => Promise<void>;
  updateQueuedMessage: (
    queuedMessageId: string,
    text: string,
    controls?: ComposerControls,
  ) => Promise<void>;
  deleteQueuedMessage: (queuedMessageId: string) => Promise<void>;
  sendQueuedMessageNow: (queuedMessageId: string) => Promise<void>;
  cancelActiveTurn: () => Promise<void>;
  createScratchProject: (displayName: string) => Promise<boolean>;
  createProjectFromExistingFolder: (selection: ProjectFolderSelection, displayName: string) => Promise<boolean>;
  runProjectAction: (
    project: ProjectSummary,
    action: ProjectAction,
  ) => Promise<void>;
  resetGeneralConversation: (eventId: number) => void;
  forgetDeletedSession: (chatId: string) => void;
  runSessionAction: (
    session: SessionSummary,
    action: SessionAction,
  ) => Promise<void>;
  submitProjectRename: (
    project: ProjectSummary,
    displayName: string,
  ) => Promise<void>;
  submitSessionRename: (
    session: SessionSummary,
    title: string,
  ) => Promise<void>;
  retryTurn: (turnId: string) => Promise<void>;
  retryTurnWithCurrentControls: (turnId: string, controls: Pick<ComposerControls, "model" | "reasoningEffort">) => Promise<void>;
  navigateCommandResult: (result: CommandPaletteResult) => void;
}

function resolveUpdate<T>(update: Updater<T>, previous: T): T {
  return typeof update === "function"
    ? (update as (previous: T) => T)(previous)
    : update;
}

function structurallyEqual(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function messageRecordsEqual(
  left: MessageRecord[] | undefined,
  right: MessageRecord[] | undefined,
): boolean {
  if (left === right) return true;
  if (!left || !right || left.length !== right.length) return false;
  return left.every((message, index) => {
    const other = right[index];
    return (
      Boolean(other) &&
      message.id === other.id &&
      message.cursor === other.cursor &&
      message.role === other.role &&
      message.status === other.status &&
      message.turn_id === other.turn_id &&
      message.text === other.text &&
      structurallyEqual(message.content_parts, other.content_parts) &&
      structurallyEqual(message.initiated, other.initiated) &&
      message.retries_turn_id === other.retries_turn_id &&
      message.delivery_state === other.delivery_state &&
      structurallyEqual(message.limitation_codes ?? [], other.limitation_codes ?? []) &&
      structurallyEqual(message.limitations ?? [], other.limitations ?? []) &&
      structurallyEqual(message.attachments ?? [], other.attachments ?? []) &&
      structurallyEqual(message.artifacts ?? [], other.artifacts ?? []) &&
      structurallyEqual(message.work_blocks ?? [], other.work_blocks ?? []) &&
      structurallyEqual(message.answer_blocks ?? [], other.answer_blocks ?? []) &&
      structurallyEqual(message.plan_document, other.plan_document) &&
      structurallyEqual(message.plan_proposal, other.plan_proposal) &&
      structurallyEqual(message.canon_proposals, other.canon_proposals) &&
      structurallyEqual(
        message.turn_activity_rows ?? [],
        other.turn_activity_rows ?? [],
      )
    );
  });
}

function reusePreviousMessageRecord(
  previousById: Map<string, MessageRecord>,
  message: MessageRecord,
): MessageRecord {
  const previous = previousById.get(message.id);
  return previous && messageRecordsEqual([previous], [message])
    ? previous
    : message;
}

function retainFrozenTurnPresentation(
  previous: MessageRecord | undefined,
  incoming: MessageRecord,
): MessageRecord {
  let retained = retainAnswerBlocks(previous, incoming);
  if (previous?.work_blocks?.length && !retained.work_blocks) {
    retained = { ...retained, work_blocks: previous.work_blocks };
  }
  if (
    previous?.turn_activity_rows?.length &&
    !retained.turn_activity_rows
  ) {
    retained = {
      ...retained,
      turn_activity_rows: previous.turn_activity_rows,
    };
  }
  return retained;
}

function completedSendingOperationState(
  state: ButlerStore,
  sendOperationId: string,
): Pick<ButlerStore, "isSending" | "sendingChatId" | "sendingOperations"> {
  const sendingOperations = { ...state.sendingOperations };
  delete sendingOperations[sendOperationId];
  const sendingChatIds = Object.values(sendingOperations);
  return {
    isSending: sendingChatIds.length > 0,
    sendingChatId: sendingChatIds.at(-1) ?? null,
    sendingOperations,
  };
}

function completedSendingOperationsForChatState(
  state: ButlerStore,
  chatId: string,
): Pick<ButlerStore, "isSending" | "sendingChatId" | "sendingOperations"> {
  const sendingOperations = Object.fromEntries(
    Object.entries(state.sendingOperations).filter(
      ([, operationChatId]) => operationChatId !== chatId,
    ),
  );
  const sendingChatIds = Object.values(sendingOperations);
  return {
    isSending: sendingChatIds.length > 0,
    sendingChatId: sendingChatIds.at(-1) ?? null,
    sendingOperations,
  };
}

function hasDeliveredAssistantEvent(
  events: TimelineEvent[],
  chatId: string,
): boolean {
  return events.some((event) => {
    if (event.type !== "message.created" && event.type !== "message.updated") {
      return false;
    }
    const message = event.payload?.message;
    return (
      message?.chat_id === chatId &&
      message.role === "assistant" &&
      message.status !== "pending" &&
      message.status !== "streaming"
    );
  });
}

function summaryAfterImmediateAssistantReply(
  summary: SessionSummaryView | null,
  replies: MessageRecord[],
): SessionSummaryView | null {
  const finalReply = [...replies]
    .reverse()
    .find((message) => message.role === "assistant" && message.turn_id);
  if (!summary || !finalReply?.turn_id) return summary;
  return {
    ...summary,
    turn_state: "delivered",
    latest_progress: {
      turn_id: finalReply.turn_id,
      state: "delivered",
      updated_at: finalReply.updated_at,
      safe_progress_rows: [],
    },
  };
}

function completeSessionView(
  chatId: string,
  messages: MessageRecord[],
  turnProgress: Record<string, TurnProgressSnapshot>,
  nextCursor?: number,
  nextCursorToken?: string,
): MessageListView | null {
  if (isDraftChatId(chatId) || messages.length === 0) return null;
  const view = {
    chat_id: chatId,
    messages,
    turn_progress: turnProgress,
    next_cursor: nextCursor ?? messageListCursor({ messages }),
    ...(nextCursorToken ? { next_cursor_token: nextCursorToken } : {}),
  };
  return messageListSyncCursor(view) > 0 ? view : null;
}

function upsertCompleteSessionView(
  views: Record<string, MessageListView>,
  view: MessageListView | null,
  protectedChatId?: string,
): Record<string, MessageListView> {
  if (!view?.chat_id || messageListSyncCursor(view) === 0) return views;
  if (cacheEntryBytes(view) > APP_CACHE_BUDGET.maxSnapshotBytes) return views;
  const previous = views[view.chat_id];
  if (
    previous &&
    messageRecordsEqual(previous.messages, view.messages) &&
    structurallyEqual(previous.turn_progress ?? {}, view.turn_progress ?? {}) &&
    previous.next_cursor === view.next_cursor &&
    previous.next_cursor_token === view.next_cursor_token
  ) {
    const touched = { ...views };
    delete touched[view.chat_id];
    touched[view.chat_id] = previous;
    return touched;
  }
  // Object insertion order is the deterministic LRU order. Reinsert a
  // touched session at the tail before evicting the oldest completed entry.
  const next = { ...views };
  delete next[view.chat_id];
  next[view.chat_id] = view;
  let totalBytes = Object.values(next).reduce(
    (total, candidate) => total + cacheEntryBytes(candidate),
    0,
  );
  for (const chatId of Object.keys(next)) {
    if (
      Object.keys(next).length <= APP_CACHE_BUDGET.maxEntries &&
      totalBytes <= APP_CACHE_BUDGET.maxBytes
    ) {
      break;
    }
    if (chatId === protectedChatId || chatId === view.chat_id) continue;
    totalBytes -= cacheEntryBytes(next[chatId]);
    delete next[chatId];
  }
  return next;
}

function boundedSessionMessages(messages: MessageRecord[]): MessageRecord[] {
  if (messages.length <= APP_CACHE_BUDGET.maxMessages) return messages;
  const active = messages.filter((message) =>
    typeof message.status === "string" &&
    ["pending", "thinking", "streaming", "retrying"].includes(message.status),
  );
  const activeSet = new Set(active);
  const activeTail = active.slice(-APP_CACHE_BUDGET.maxMessages);
  const completedLimit = Math.max(
    0,
    APP_CACHE_BUDGET.maxMessages - activeTail.length,
  );
  const completed = messages
    .filter((message) => !activeSet.has(message))
    .slice(-completedLimit);
  return [...completed, ...activeTail].sort(
    (left, right) => Number(left.cursor ?? 0) - Number(right.cursor ?? 0),
  );
}

function snapshotActiveSessionView(
  state: ButlerStore,
): Record<string, MessageListView> {
  return upsertCompleteSessionView(
    state.sessionMessageViews,
    completeSessionView(state.activeChatId, state.messages, state.turnProgress),
    state.activeChatId,
  );
}

function applyMessageListView(
  state: ButlerStore,
  view: MessageListView,
): ButlerStore | Partial<ButlerStore> {
  const chatId = view.chat_id ?? state.activeChatId;
  const incomingTurnProgress = view.turn_progress ?? {};
  const mergedTurnProgress =
    state.activeChatId === chatId
      ? mergeTurnProgressSnapshotMap(state.turnProgress, incomingTurnProgress)
      : incomingTurnProgress;
  const previousById = new Map(
    state.messages.map((message) => [message.id, message]),
  );
  const sameSessionMessages =
    state.activeChatId === chatId
      ? state.messages.filter((message) => message.chat_id === chatId)
      : [];
  const sourceMessages =
    sameSessionMessages.length > 0
      ? mergeMessages(sameSessionMessages, view.messages ?? [])
      : (view.messages ?? []);
  const boundedMessages = boundedSessionMessages(sourceMessages);
  const prunedTurnProgress = pruneReplacedClientTurnProgress(
    mergedTurnProgress,
    boundedMessages,
  );
  const messages = freezeMessageWorkBlocks(
    boundedMessages.map((message) => {
      const previous = previousById.get(message.id);
      return retainFrozenTurnPresentation(previous, message);
    }),
    prunedTurnProgress,
  ).map((message) => reusePreviousMessageRecord(previousById, message));
  const sessionMessageViews = upsertCompleteSessionView(
    state.sessionMessageViews,
    completeSessionView(
      chatId,
      messages,
      prunedTurnProgress,
      view.next_cursor,
      view.next_cursor_token,
    ),
    state.activeChatId,
  );
  if (
    messageRecordsEqual(state.messages, messages) &&
    structurallyEqual(state.turnProgress, prunedTurnProgress) &&
    state.sessionMessageViews === sessionMessageViews &&
    !state.messageLoadPending
  ) {
    return state;
  }
  return {
    messages: messageRecordsEqual(state.messages, messages)
      ? state.messages
      : messages,
    turnProgress: structurallyEqual(state.turnProgress, prunedTurnProgress)
      ? state.turnProgress
      : prunedTurnProgress,
    sessionMessageViews,
    messageLoadPending: false,
  };
}

export function messageListViewFromSessionView(view: SessionView): MessageListView {
  const turnProgress =
    view.latest_turn?.id && view.latest_turn.progress
      ? { [view.latest_turn.id]: {
          ...turnProgressOf(view.latest_turn),
          started_at: view.latest_turn.created_at,
        } }
      : {};
  return {
    chat_id: view.session_id,
    messages: withCanonProposals(view.messages, view.canon_proposals ?? []),
    turn_progress: turnProgress,
    next_cursor: view.message_window.next_cursor,
    ...(view.message_window.next_cursor_token
      ? { next_cursor_token: view.message_window.next_cursor_token }
      : {}),
  };
}

function summaryFromSessionView(view: SessionView): SessionSummaryView {
  const latestProgress = view.latest_turn ? {
    ...turnProgressOf(view.latest_turn),
    started_at: view.latest_turn.created_at,
  } : {
    state: "idle",
    safe_progress_rows: [],
    updated_at: view.updated_at,
  };
  return {
    session_id: view.session_id,
    branch_seed: view.branch_seed,
    imported: view.imported,
    turn_state: view.latest_turn?.state ?? "idle",
    latest_progress: latestProgress,
    latest_turn_cancellable: view.latest_turn?.cancellable,
    latest_turn_subsession_result:
      view.latest_turn?.execution_controls?.subsession_result,
    branch_info: view.branch ?? undefined,
    context_details: view.context ?? undefined,
    artifacts: view.artifacts,
    automation_targets: view.automations,
    skills_used: view.skills_used ?? [],
    worker_activity: view.workers.filter((worker) =>
      isWorkerVisibleInComposer(worker),
    ),
    work_streams: view.work_streams,
    steward_children: view.steward_children,
    subtasks: view.subtasks,
  };
}

function upsertSessionView(
  views: Record<string, SessionView>,
  view: SessionView,
): Record<string, SessionView> {
  view = mergeSessionViewWindow(views[view.session_id], view);
  const normalized = view.messages.length > view.cursors.messages
    ? {
        ...view,
        cursors: { ...view.cursors, messages: view.messages.length },
      }
    : view;
  const previous = views[normalized.session_id];
  if (previous && structurallyEqual(previous, normalized)) return views;
  return { ...views, [normalized.session_id]: normalized };
}

function mergeWorkerActivityForActiveSummary(
  current: SessionSummaryView | null,
  incoming: SessionSummaryView,
): SessionSummaryView {
  const currentWorkers = current?.worker_activity ?? [];
  if (currentWorkers.length === 0) return incoming;
  const incomingWorkers = incoming.worker_activity ?? [];
  const incomingById = new Set(
    incomingWorkers.map((worker) => worker.worker_id),
  );
  const incomingParentKeys = new Set(
    incomingWorkers
      .filter((worker) => worker.activity_kind === "planned")
      .map((worker) => worker.task_id ?? worker.orchestration_id)
      .filter((key): key is string => Boolean(key)),
  );
  const incomingState =
    incoming.latest_progress?.state ?? incoming.turn_state ?? "";
  const shouldPreserveActiveWorkers = isNonTerminalTurnState(incomingState);
  if (!shouldPreserveActiveWorkers) return incoming;
  const preserved = currentWorkers.filter(
    (worker) =>
      isWorkerVisibleInComposer(worker) &&
      !incomingById.has(worker.worker_id) &&
      !(
        worker.activity_kind === "worker" &&
        worker.orchestration_id &&
        incomingParentKeys.has(worker.orchestration_id)
      ),
  );
  if (preserved.length === 0) return incoming;
  return {
    ...incoming,
    worker_activity: [...incomingWorkers, ...preserved],
  };
}

function isNonTerminalTurnState(state: string): boolean {
  return (
    Boolean(state) &&
    ![
      "failed",
      "cancelled",
      "delivered",
      "complete",
      "completed",
      "idle",
    ].includes(state)
  );
}

const EMPTY_AUTHORITY_APPROVAL_CARDS: AuthorityApprovalCard[] = [];

/**
 * Narrow the durable authority projection fail-closed: only records whose
 * every renderable field has the exact expected type become UI cards, and
 * response order is preserved unchanged. Raw records are never spread into
 * the public shape.
 */
function normalizeAuthorityApprovals(
  view: AuthorityRequestsTransportView,
): AuthorityApprovalCard[] {
  if (!Array.isArray(view.requests)) return EMPTY_AUTHORITY_APPROVAL_CARDS;
  const cards: AuthorityApprovalCard[] = [];
  for (const entry of view.requests) {
    const card = normalizeAuthorityApprovalCard(entry);
    if (card) cards.push(card);
  }
  return cards;
}

function normalizeAuthorityApprovalCard(
  entry: unknown,
): AuthorityApprovalCard | null {
  if (!entry || typeof entry !== "object" || Array.isArray(entry)) return null;
  const record = entry as Record<string, unknown>;
  if (typeof record.request_ref !== "string" || !record.request_ref.trim()) {
    return null;
  }
  if (record.category !== "command" && record.category !== "reviewed_effect") return null;
  if (typeof record.reason !== "string" || !record.reason.trim()) return null;
  if (typeof record.executable !== "string" || !record.executable.trim()) {
    return null;
  }
  if (
    typeof record.command_count !== "number" ||
    !Number.isSafeInteger(record.command_count) ||
    record.command_count < 1
  ) {
    return null;
  }
  const approval = normalizeApprovalSummary(record.approval);
  return {
    requestRef: record.request_ref,
    category: record.category,
    reason: record.reason,
    executable: record.executable,
    commandCount: record.command_count,
    ...(record.scope && typeof record.scope === "object" && "title" in record.scope && "description" in record.scope &&
      typeof record.scope.title === "string" && typeof record.scope.description === "string"
      ? { scope: { title: record.scope.title, description: record.scope.description } } : {}),
    ...(approval ? { approval } : {}),
    ...(typeof record.source_turn_id === "string" ? { sourceTurnId: record.source_turn_id } : {}),
    ...(typeof record.source_call_id === "string" ? { sourceCallId: record.source_call_id } : {}),
    ...(typeof record.source_session_id === "string" ? { sourceSessionId: record.source_session_id } : {}),
  };
}

type AuthorityDecisionKind = "allowed" | "denied" | "modified";
type AuthorityDecisionAction = "allow" | "deny" | "modify";

function isAcceptedAuthorityDecisionResponse(
  view: AuthorityDecisionTransportView,
  requestRef: string,
  decision: AuthorityDecisionKind,
): boolean {
  return (
    view.request_ref === requestRef &&
    view.decision === decision &&
    typeof view.scheduled === "boolean"
  );
}

function normalizedAuthorityAlternative(value: string): string | null {
  return value.trim() ? value : null;
}

async function submitAuthorityDecision(input: {
  action: AuthorityDecisionAction;
  scope?: "once" | "conversation" | "site" | "always";
  alternative?: string;
  decision: AuthorityDecisionKind;
  requestRef: string;
  sessionId: string;
}): Promise<boolean> {
  const view = await api<AuthorityDecisionTransportView>(
    `/authority-requests/${encodeURIComponent(input.requestRef)}/${input.action}?session_id=${encodeURIComponent(input.sessionId)}`,
    {
      method: "POST",
      ...(input.action === "allow" ? { body: JSON.stringify({ scope: input.scope ?? "once" }) } : {}),
      ...(input.action === "deny" && input.scope === "always" ? { body: JSON.stringify({ scope: input.scope }) } : {}),
      ...(input.action === "modify"
        ? { body: JSON.stringify({ alternative: input.alternative }) }
        : {}),
    },
  );
  return isAcceptedAuthorityDecisionResponse(
    view,
    input.requestRef,
    input.decision,
  );
}

function applySessionView(
  state: ButlerStore,
  view: SessionView,
): ButlerStore | Partial<ButlerStore> {
  const previous = state.sessionViews[view.session_id];
  const loaded = state.activeChatId === view.session_id ? state.messages : state.sessionMessageViews[view.session_id]?.messages ?? [];
  const retained = [...loaded, ...view.messages];
  const turns = new Set(retained.map(m => m.turn_id));
  const messageIds = new Set(retained.map(m => m.id));
  const proposals = new Map([...previous?.canon_proposals ?? [], ...view.canon_proposals ?? []].map(p => [p.proposal_id, p]));
  view = { ...view, canon_proposals: [...proposals.values()].filter(p => turns.has(p.turn_id)) };
  const answers = new Map([...previous?.question_answers ?? [], ...view.question_answers ?? []].map(a => [a.request_ref, a]));
  view = { ...view, question_answers: [...answers.values()].filter(a => turns.has(a.source_turn_id) || messageIds.has(a.followup_message_id)) };
  const sessionViews = upsertSessionView(state.sessionViews, view);
  view = sessionViews[view.session_id] ?? view;
  if (state.activeChatId !== view.session_id) {
    return sessionViews === state.sessionViews ? state : { sessionViews };
  }
  const messageListView = messageListViewFromSessionView(view);
  const incomingSummary = summaryFromSessionView(view);
  const previousSummary =
    state.summary?.session_id === view.session_id ? state.summary : null;
  const summary = mergeWorkerActivityForActiveSummary(
    previousSummary,
    mergeSessionSummaryForPendingTurn(previousSummary, incomingSummary),
  );
  const previousTurnProgress =
    state.activeChatId === view.session_id ? state.turnProgress : {};
  const summaryTurnProgress = mergeTurnProgressFromSummary(
    previousTurnProgress,
    summary,
  );
  const mergedTurnProgress = mergeTurnProgressSnapshotMap(
    summaryTurnProgress,
    messageListView.turn_progress ?? {},
  );
  const previousById = new Map(
    state.messages.map((message) => [message.id, message]),
  );
  const sameSessionMessages =
    state.activeChatId === view.session_id
      ? state.messages.filter((message) => message.chat_id === view.session_id)
      : [];
  const sourceMessages =
    sameSessionMessages.length > 0
      ? withCanonProposals(mergeMessages(sameSessionMessages, messageListView.messages ?? []), view.canon_proposals ?? [])
      : (messageListView.messages ?? []);
  const boundedMessages = boundedSessionMessages(sourceMessages);
  const turnProgress = pruneStaleServerTurnProgress(
    pruneReplacedClientTurnProgress(mergedTurnProgress, boundedMessages),
    view.latest_turn?.id,
  );
  const messages = freezeMessageWorkBlocks(boundedMessages.map((message) => {
    const previous = previousById.get(message.id);
    const retainedMessage = retainFrozenTurnPresentation(previous, message);
    const frozen = freezeMessageWorkBlocksForRecord(
      retainedMessage,
      retainedMessage.turn_id
        ? turnProgress[retainedMessage.turn_id]
        : undefined,
    );
    return reusePreviousMessageRecord(previousById, frozen);
  }), turnProgress);
  const sessionMessageViews = upsertCompleteSessionView(
    state.sessionMessageViews,
    completeSessionView(
      view.session_id,
      messages,
      turnProgress,
      view.message_window.next_cursor,
      view.message_window.next_cursor_token,
    ),
    state.activeChatId,
  );
  return {
    messages: messageRecordsEqual(state.messages, messages)
      ? state.messages
      : messages,
    turnProgress: structurallyEqual(state.turnProgress, turnProgress)
      ? state.turnProgress
      : turnProgress,
    summary: structurallyEqual(state.summary, summary)
      ? state.summary
      : summary,
    sessionView: structurallyEqual(state.sessionView, view)
      ? state.sessionView
      : view,
    sessionViews,
    ...(Array.isArray(view.authority_requests) ? { authorityApprovals: { sessionId: view.session_id,
      cards: normalizeAuthorityApprovals({ requests: view.authority_requests }),
      permissions: state.authorityApprovals?.sessionId === view.session_id ? state.authorityApprovals.permissions : [],
    } } : {}),
    sessionMessageViews,
    messageLoadPending: false,
  };
}

let activeSessionGeneration = 0;
let nextSessionViewRequestToken = 0;
const latestSessionViewRequestByChat = new Map<string, number>();
// A failed or superseded snapshot still needs a full read.
const pendingSessionViewSnapshots = new Set<string>();
let nextAuthorityApprovalRefreshToken = 0;
const latestAuthorityApprovalRefreshBySession = new Map<string, number>();

function beginSessionViewRequest(
  chatId: string,
  get: () => ButlerStore,
  options?: SessionViewRefreshOptions,
  allowInactive = false,
): () => boolean {
  const requestToken = ++nextSessionViewRequestToken;
  latestSessionViewRequestByChat.set(chatId, requestToken);
  if (options?.snapshot) pendingSessionViewSnapshots.add(chatId);
  const requestGeneration = activeSessionGeneration;
  return () =>
    options?.isCurrent?.() !== false &&
    (allowInactive || get().activeChatId === chatId) &&
    activeSessionGeneration === requestGeneration &&
    latestSessionViewRequestByChat.get(chatId) === requestToken;
}

let lastGeneralClearEvent = 0;

function forgottenSessionPatch(state: ButlerStore, chatId: string): Partial<ButlerStore> {
  const sessionViews = { ...state.sessionViews };
  delete sessionViews[chatId];
  const sessionMessageViews = { ...state.sessionMessageViews };
  delete sessionMessageViews[chatId];
  return { sessionViews, sessionMessageViews, ...(state.activeChatId === chatId ? {
    messages: [], summary: null, turnProgress: {}, sessionView: null,
    sessionQueue: [], authorityApprovals: null, messageLoadPending: false,
  } : {}) };
}

const initialSettings = readCachedSettings();
setAppCopyLanguage(initialSettings.language);

const INITIAL_CHAT_ID = "draft:chat";

export const useButlerStore = create<ButlerStore>()((set, get) => ({
  leftOpen: false,
  sessionInfoOpen: false,
  sessionInfoHeldChat: null,
  taskGraphEnabled: false,
  leftPanelWidth: DEFAULT_LEFT_PANEL_WIDTH,
  sidebarChatsCollapsed: false,
  sidebarProjectsCollapsed: false,
  sidebarCollapsedProjectIds: [],
  view: initialDocumentView(),
  settingsReturnView: { kind: "session" },
  activeChatId: INITIAL_CHAT_ID,
  navigation: EMPTY_NAVIGATION,
  navigationLoaded: false,
  navigationGeneration: 0,
  messages: [],
  sessionView: null,
  sessionViews: {},
  projectWorkspaceKinds: readCachedProjectWorkspaceKinds(),
  projectDashboardGit: {},
  observerSessionId: null,
  observerTargetTurnId: null,
  observerHistory: [],
  messageLoadPending: false,
  optimisticSessionStart: null,
  pendingProjectDocumentAttachment: null,
  sessionMessageViews: {},
  summary: null,
  turnProgress: {},
  sessionQueue: [],
  authorityApprovals: null,
  settings: initialSettings,
  modelCatalog: EMPTY_MODEL_CATALOG,
  modelCatalogState: "loading",
  status: { label: "connecting", tone: "muted" },
  isSending: false,
  sendingChatId: null,
  sendingOperations: {},
  retryingTurnId: null,
  creatingProject: false,
  projectCreateDialogOpen: false,
  commandOpen: false,
  liveConnectionLost: false,
  agentNotice: null,
  renameProject: null,
  renameSession: null,

  setLeftOpen: (value) => set(state => ({ leftOpen: resolveUpdate(value, state.leftOpen) })),
  openArtifact: (artifact, session) => {
    if (artifact.kind === "doc") { openDocument({ ...artifact, chat_id: artifact.session_id }); return; }
    const state = get();
    useFileViewerState.getState().open(session || state.activeChatId, { kind: "artifact", id: artifact.id, artifact });
    if (state.view.kind !== "session") void state.setView({ kind: "session" });
  },
  setLeftPanelWidth: (leftPanelWidth) => set({ leftPanelWidth }),
  setSidebarChatsCollapsed: (value) =>
    set((state) => ({
      sidebarChatsCollapsed: resolveUpdate(value, state.sidebarChatsCollapsed),
    })),
  setSidebarProjectsCollapsed: (value) =>
    set((state) => ({
      sidebarProjectsCollapsed: resolveUpdate(
        value,
        state.sidebarProjectsCollapsed,
      ),
    })),
  setSidebarCollapsedProjectIds: (projectIds) =>
    set((state) => ({
      sidebarCollapsedProjectIds: resolveUpdate(
        projectIds,
        state.sidebarCollapsedProjectIds,
      ),
    })),
  hydrateFreshUiState: () =>
    set({ leftOpen: freshAppUiPanelState(currentAdaptiveMode(chromeEnvironment()), false).leftOpen }),
  hydrateUiState: (uiState) => {
    const panels = restoreAdaptivePanelState({
      mode: currentAdaptiveMode(chromeEnvironment()),
      leftOpen: uiState.left_open,
      rightOpen: false,
    });
    // Restoring never replaces a conversation already opened in this run.
    const opened = get().activeChatId !== INITIAL_CHAT_ID;
    set({
      activeChatId: opened ? get().activeChatId : uiState.active_session_id,
      messageLoadPending: opened ? get().messageLoadPending : isServerBackedSessionId(uiState.active_session_id),
      view: initialDocumentView(),
      leftOpen: panels.leftOpen,
      sessionInfoOpen: uiState.session_info_open === true,
      taskGraphEnabled: uiState.task_graph_enabled === true,
      leftPanelWidth: uiState.left_panel_width,
      sidebarChatsCollapsed: uiState.sidebar_chats_collapsed,
      sidebarProjectsCollapsed: uiState.sidebar_projects_collapsed,
      sidebarCollapsedProjectIds: uiState.sidebar_collapsed_project_ids,
    });
  },
  setView: async (view) => {
    const leave = leaveCanonEditor();
    if (leave !== true && !await leave) return;
    set({ view });
  },
  openSettings: async (section = "general") => {
    const leave = leaveCanonEditor();
    if (leave !== true && !await leave) return;
    if (openSettingsWindow(section)) return;
    set((state) => ({
      settingsReturnView:
        state.view.kind === "settings" ? state.settingsReturnView : state.view,
      view: { kind: "settings", section: normalizeSettingsSectionId(section) },
    }));
  },
  closeSettings: () =>
    set((state) => ({
      view: state.settingsReturnView ?? { kind: "session" },
    })),
  setActiveChatId: (activeChatId) =>
    set({
      activeChatId,
      observerSessionId: null,
      observerTargetTurnId: null,
      observerHistory: [],
    }),
  noteNavigationEvent: () =>
    set((state) => ({ navigationGeneration: state.navigationGeneration + 1 })),
  setNavigation: (navigation, options) =>
    set((state) => {
      if (
        options?.requestGeneration !== undefined &&
        options.requestGeneration !== state.navigationGeneration
      ) return state;
      const nextNavigation = options?.preserveOptimisticSession === false
        ? navigation
        : navigationWithOptimisticSession(
          navigation,
          state.optimisticSessionStart,
        );
      const activeLocalSession = findSessionSummary(
        state.navigation,
        state.activeChatId,
      );
      const displayedNavigation =
        options?.preserveOptimisticSession !== false &&
        state.isSending &&
        activeLocalSession &&
        !findSessionSummary(nextNavigation, state.activeChatId)
          ? navigationWithSessionSummary(nextNavigation, activeLocalSession)
          : nextNavigation;
      if (structurallyEqual(state.navigation, displayedNavigation)) return state.navigationLoaded ? state : { navigationLoaded: true };
      return { navigation: displayedNavigation, navigationLoaded: true };
    }),
  setMessages: (messages) =>
    set((state) => {
      const nextMessages = resolveUpdate(messages, state.messages);
      const frozenMessages = freezeMessageWorkBlocks(
        nextMessages,
        state.turnProgress,
      );
      return messageRecordsEqual(state.messages, frozenMessages)
        ? state
        : { messages: frozenMessages };
    }),
  setMessageListView: (view) =>
    set((state) => applyMessageListView(state, view)),
  setSessionView: (view) => set((state) => applySessionView(state, view)),
  setProjectDashboardGit: (projectId, git) => {
    const isRepo = reportedGitRepo({ git });
    if (isRepo === undefined || get().projectDashboardGit[projectId] === isRepo) return;
    set((state) => ({ projectDashboardGit: { ...state.projectDashboardGit, [projectId]: isRepo } }));
  },
  openSessionObserver: (sessionId, targetTurnId) => {
    set((state) => ({
      observerSessionId: sessionId,
      observerTargetTurnId: targetTurnId ?? null,
      observerHistory: state.observerSessionId && state.observerSessionId !== sessionId
        ? [...state.observerHistory, { sessionId: state.observerSessionId, targetTurnId: state.observerTargetTurnId }]
        : state.observerSessionId ? state.observerHistory : [],
    }));
  },
  goBackSessionObserver: () => set((state) => {
    const previous = state.observerHistory.at(-1);
    return previous ? {
      observerSessionId: previous.sessionId,
      observerTargetTurnId: previous.targetTurnId,
      observerHistory: state.observerHistory.slice(0, -1),
    } : {};
  }),
  closeSessionObserver: () => set({ observerSessionId: null, observerTargetTurnId: null, observerHistory: [] }),
  setSummary: (summary) =>
    set((state) => {
      const resolvedSummary = resolveUpdate(summary, state.summary);
      const nextSummary = structurallyEqual(state.summary, resolvedSummary)
        ? state.summary
        : resolvedSummary;
      const turnProgress = mergeTurnProgressFromSummary(
        state.turnProgress,
        nextSummary,
      );
      const messages = freezeMessageWorkBlocks(state.messages, turnProgress);
      if (
        state.summary === nextSummary &&
        state.turnProgress === turnProgress &&
        state.messages === messages
      ) {
        return state;
      }
      return {
        summary: nextSummary,
        turnProgress,
        messages,
      };
    }),
  setTurnProgress: (turnProgress) =>
    set((state) => {
      const nextTurnProgress = resolveUpdate(turnProgress, state.turnProgress);
      const resolvedTurnProgress =
        state.turnProgress === nextTurnProgress ||
        structurallyEqual(state.turnProgress, nextTurnProgress)
          ? state.turnProgress
          : nextTurnProgress;
      const messages = freezeMessageWorkBlocks(
        state.messages,
        resolvedTurnProgress,
      );
      return state.turnProgress === resolvedTurnProgress &&
        state.messages === messages
        ? state
        : { turnProgress: resolvedTurnProgress, messages };
    }),
  applyTimelineEvents: (events) => {
    set((state) => {
      const next = applyTimelineEventsToViewState(events, state.activeChatId, {
        messages: state.messages,
        summary: state.summary,
        turnProgress: state.turnProgress,
      });
      const completedSendState = hasDeliveredAssistantEvent(
        events,
        state.activeChatId,
      )
        ? completedSendingOperationsForChatState(state, state.activeChatId)
        : null;
      if (
        next.messages === state.messages &&
        next.summary === state.summary &&
        next.turnProgress === state.turnProgress &&
        !completedSendState
      ) {
        return state;
      }
      return {
        ...next,
        ...(completedSendState ?? {}),
      };
    });
    reconcileAnswerDrafts(events);
  },
  setSettings: (settings) =>
    set((state) => {
      const nextSettings = settingsWithDefaults(settings);
      setAppCopyLanguage(nextSettings.language);
      writeCachedSettings(nextSettings);
      return structurallyEqual(state.settings, nextSettings)
        ? state
        : { settings: nextSettings };
    }),
  setModelCatalog: (modelCatalog) =>
    set((state) => {
      const modelCatalogState =
        runtimeModels(modelCatalog).length > 0 ? "ready" : "unavailable";
      if (
        structurallyEqual(state.modelCatalog, modelCatalog) &&
        state.modelCatalogState === modelCatalogState
      ) {
        return state;
      }
      return { modelCatalog, modelCatalogState };
    }),
  setModelCatalogState: (modelCatalogState) => set({ modelCatalogState }),
  setStatus: (status) =>
    set((state) => {
      const nextStatus = resolveUpdate(status, state.status);
      return structurallyEqual(state.status, nextStatus)
        ? state
        : { status: nextStatus };
    }),
  setIsSending: (isSending) =>
    set((state) => ({
      isSending,
      sendingChatId: isSending
        ? (state.sendingChatId ?? state.activeChatId)
        : null,
      sendingOperations: isSending ? state.sendingOperations : {},
    })),
  setRetryingTurnId: (retryingTurnId) => set({ retryingTurnId }),
  setCreatingProject: (creatingProject) => set({ creatingProject }),
  setProjectCreateDialogOpen: (projectCreateDialogOpen) =>
    set({ projectCreateDialogOpen }),
  setCommandOpen: (commandOpen) => set({ commandOpen }),
  setRenameProject: (renameProject) => set({ renameProject }),
  setRenameSession: (renameSession) => set({ renameSession }),

  openSession: async (chatId, sessionTitle) => {
    const leave = leaveCanonEditor();
    if (leave !== true && !await leave) return;
    set((state) => {
      const sessionMessageViews = snapshotActiveSessionView(state);
      const storedSessionView = state.sessionViews[chatId] ?? null;
      const storedMessageView = storedSessionView
        ? messageListViewFromSessionView(storedSessionView)
        : null;
      const memoryView = sessionMessageViews[chatId];
      const cached =
        memoryView && messageListSyncCursor(memoryView) > 0
          ? memoryView
          : (storedMessageView ?? readCachedMessageListSync(chatId));
      const completeCached = cached && messageListSyncCursor(cached) > 0;
      const turnProgress = cached?.turn_progress ?? {};
      const nextSessionMessageViews = completeCached
        ? upsertCompleteSessionView(sessionMessageViews, {
            ...cached,
            chat_id: chatId,
          })
        : sessionMessageViews;
      return {
        activeChatId: chatId,
        sessionInfoHeldChat: null,
        activeChatTitle: sessionTitle,
        leftOpen: currentAdaptiveMode(chromeEnvironment()) === "expanded"
          ? state.leftOpen : false,
        observerSessionId: null,
        observerTargetTurnId: null,
        observerHistory: [],
        view: { kind: "session" },
        summary: storedSessionView
          ? summaryFromSessionView(storedSessionView)
          : null,
        sessionView: storedSessionView,
        sessionQueue: [],
        messages: completeCached
          ? freezeMessageWorkBlocks(cached.messages, turnProgress)
          : [],
        turnProgress: completeCached ? turnProgress : {},
        sessionMessageViews: nextSessionMessageViews,
        messageLoadPending:
          isServerBackedSessionId(chatId) &&
          !completeCached &&
          !storedSessionView,
        status: state.status,
      };
    });
  },
  openNewChat: () => get().openSession("draft:chat"),
  openNewProjectChat: (projectId) =>
    get().openSession(projectDraftId(projectId)),
  openNewGroupChat: (groupId) => get().openSession(groupDraftId(groupId)),
  startProjectChatWithDocument: (projectId, document) => {
    set({ pendingProjectDocumentAttachment: { projectId, document } });
    get().openNewProjectChat(projectId);
  },
  clearPendingProjectDocumentAttachment: () =>
    set({ pendingProjectDocumentAttachment: null }),
  openProjectDashboard: async (projectId) => {
    const leave = leaveCanonEditor();
    if (leave !== true && !await leave) return;
    const dashboards = useProjectDashboardState.getState();
    dashboards.update(projectId, { activationRevision: (dashboards.projects[projectId]?.activationRevision ?? 0) + 1 });
    set((state) => ({
      view: { kind: "project-dashboard", projectId },
      leftOpen: currentAdaptiveMode(chromeEnvironment()) === "expanded" ? state.leftOpen : false,
    }));
  },

  refreshNavigation: async (options) => {
    const requestGeneration = get().navigationGeneration;
    try {
      const data = await api<NavigationView>("/navigation");
      if (options?.isCurrent && !options.isCurrent()) return false;
      get().setNavigation(data, { requestGeneration });
      return true;
    } catch {
      // Navigation refresh is opportunistic; message delivery should remain visible.
      return false;
    }
  },

  refreshSessionView: async (chatId = get().activeChatId, options) => {
    if (!isServerBackedSessionId(chatId)) return false;
    const isCurrentRequest = beginSessionViewRequest(chatId, get, options);
    try {
      const currentCursorToken =
        get().sessionView?.session_id === chatId
          ? get().sessionView?.message_window.next_cursor_token
          : undefined;
      const query = new URLSearchParams({ session_id: chatId });
      if (currentCursorToken && !pendingSessionViewSnapshots.has(chatId)) {
        query.set("cursor_token", currentCursorToken);
      }
      const data = await api<SessionView>(
        `/session-view?${query.toString()}`,
      );
      if (!isCurrentRequest()) return false;
      set((state) => applySessionView(state, data));
      pendingSessionViewSnapshots.delete(chatId);
      void writeCachedMessageList(chatId, messageListViewFromSessionView(data));
      // The durable authority projection rides the existing session-view
      // convergence. It must never fail or delay the canonical refresh.
      void get().refreshAuthorityApprovals(chatId);
      return true;
    } catch (error) {
      markComputerUnreachable(findSessionSummary(get().navigation, chatId)?.computer_id, error);
      // Keep the last canonical snapshot visible on transient failures.
      return false;
    }
  },

  refreshSessionObserver: async (sessionId = get().observerSessionId ?? "", options) => {
    if (!isServerBackedSessionId(sessionId)) return false;
    const isCurrentRequest = beginSessionViewRequest(sessionId, get, options, true);
    try {
      const currentCursorToken =
        get().sessionViews[sessionId]?.message_window.next_cursor_token;
      const query = new URLSearchParams({ session_id: sessionId });
      if (currentCursorToken && !pendingSessionViewSnapshots.has(sessionId)) {
        query.set("cursor_token", currentCursorToken);
      }
      const data = await api<SessionView>(`/session-view?${query.toString()}`);
      if (!isCurrentRequest()) return false;
      set((state) => applySessionView(state, data));
      pendingSessionViewSnapshots.delete(sessionId);
      return true;
    } catch {
      return false;
    }
  },

  cancelObservedSteward: async (relationId) => {
    const parentSessionId = get().activeChatId;
    if (!isServerBackedSessionId(parentSessionId) || !relationId.trim()) return false;
    try {
      await api(`/steward-relations/${encodeURIComponent(relationId)}/cancel`, {
        method: "POST",
        body: JSON.stringify({ parent_session_id: parentSessionId }),
      });
      await get().refreshSessionObserver();
      await get().refreshSessionView(parentSessionId);
      return true;
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.stewardStopFailed, { id: `steward-stop-${relationId}` });
      return false;
    }
  },

  resumeObservedSteward: async (relationId, parentSessionId = get().activeChatId) => {
    if (!isServerBackedSessionId(parentSessionId) || !relationId.trim()) return false;
    try {
      await api(`/steward-relations/${encodeURIComponent(relationId)}/resume`, {
        method: "POST",
        body: JSON.stringify({ parent_session_id: parentSessionId }),
      });
      await get().refreshSessionObserver();
      if (parentSessionId === get().activeChatId) await get().refreshSessionView(parentSessionId);
      return true;
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.stewardResumeFailed, { id: `steward-resume-${relationId}` });
      return false;
    }
  },

  reloadMessages: async (chatId = get().activeChatId) => {
    if (!isServerBackedSessionId(chatId)) return;
    const isCurrentRequest = beginSessionViewRequest(chatId, get);
    let cached: MessageListView | null = null;
    try {
      try {
        cached = await readCachedMessageList(chatId);
      } catch {
        // Cache reads are opportunistic; fall through to the server.
      }
      if (!isCurrentRequest()) return;
      if (cached) {
        const cursor = messageListSyncCursor(cached);
        if (cursor > 0) {
          set((state) => applyMessageListView(state, cached!));
        }
      }
      const query = new URLSearchParams({ session_id: chatId });
      if (cached?.next_cursor_token && !pendingSessionViewSnapshots.has(chatId)) {
        query.set("cursor_token", cached.next_cursor_token);
      }
      const snapshot = await api<SessionView>(`/session-view?${query.toString()}`);
      if (!isCurrentRequest()) return;
      set((state) => applySessionView(state, snapshot));
      pendingSessionViewSnapshots.delete(chatId);
      void writeCachedMessageList(
        chatId,
        messageListViewFromSessionView(snapshot),
      );
    } catch (error) {
      markComputerUnreachable(findSessionSummary(get().navigation, chatId)?.computer_id, error);
      // Keep the already visible timeline if refresh fails; the status pill carries the error.
    }
  },

  refreshSessionSummary: async (chatId = get().activeChatId) => {
    if (!isServerBackedSessionId(chatId)) return;
    const isCurrentRequest = beginSessionViewRequest(chatId, get);
    try {
      const cursorToken =
        get().sessionView?.session_id === chatId
          ? get().sessionView?.message_window.next_cursor_token
          : undefined;
      const query = new URLSearchParams({ session_id: chatId });
      if (cursorToken && !pendingSessionViewSnapshots.has(chatId)) {
        query.set("cursor_token", cursorToken);
      }
      const data = await api<SessionView>(`/session-view?${query.toString()}`);
      if (!isCurrentRequest()) return;
      set((state) => applySessionView(state, data));
      pendingSessionViewSnapshots.delete(chatId);
      void writeCachedMessageList(chatId, messageListViewFromSessionView(data));
    } catch {
      // Preserve the visible turn summary on transient refresh failures.
      // The live event stream is authoritative enough to keep the UI stable.
    }
  },

  acceptPlanProposal: (sessionId, messageId, controls) => requestPlanProposalAccept(sessionId, messageId, controls, set, get),

  refreshSessionQueue: async (chatId = get().activeChatId) => {
    if (!isServerBackedSessionId(chatId)) {
      if (get().activeChatId === chatId) set({ sessionQueue: [] });
      return;
    }
    try {
      const data = await api<SessionQueueView>(
        `/session-queue?session_id=${encodeURIComponent(chatId)}`,
      );
      if (get().activeChatId !== chatId) return;
      set({ sessionQueue: data.queued_messages });
    } catch {
      if (get().activeChatId === chatId) set({ sessionQueue: [] });
    }
  },

  refreshAuthorityApprovals: async (sessionId = get().activeChatId) => {
    if (!isServerBackedSessionId(sessionId)) return false;
    const requestToken = ++nextAuthorityApprovalRefreshToken;
    latestAuthorityApprovalRefreshBySession.set(sessionId, requestToken);
    try {
      const data = await api<AuthorityRequestsTransportView & { permissions?: import("./types.ts").ConversationPermissionView[] }>(
        `/authority-requests?session_id=${encodeURIComponent(sessionId)}`,
      );
      if (data.session_id !== sessionId) return false;
      const cards = normalizeAuthorityApprovals(data);
      // Only the latest refresh for the still-active session may project.
      if (
        latestAuthorityApprovalRefreshBySession.get(sessionId) !== requestToken ||
        get().activeChatId !== sessionId
      ) {
        return false;
      }
      const next: AuthorityApprovalProjection = { sessionId, cards, permissions: data.permissions ?? [] };
      // A transient fetch failure keeps the previous same-session projection.
      if (structurallyEqual(get().authorityApprovals, next)) return true;
      set({ authorityApprovals: next });
      return true;
    } catch {
      return false;
    }
  },

  allowAuthorityRequest: async (
    requestRef,
    sessionId = get().activeChatId,
    scope = "once",
  ) => {
    if (!isServerBackedSessionId(sessionId) || !requestRef.trim()) return false;
    try {
      if (!await submitAuthorityDecision({
        action: "allow",
        scope,
        decision: "allowed",
        requestRef,
        sessionId,
      })) return false;
      return await get().refreshAuthorityApprovals(sessionId);
    } catch {
      return false;
    }
  },

  revokeConversationPermission: async (grantRef, sessionId = get().activeChatId) => {
    try {
      await api(`/authority-permissions/${encodeURIComponent(grantRef)}?session_id=${encodeURIComponent(sessionId)}`, { method: "DELETE" });
      return await get().refreshAuthorityApprovals(sessionId);
    } catch { return false; }
  },

  denyAuthorityRequest: async (
    requestRef,
    sessionId = get().activeChatId,
    options,
  ) => {
    if (!isServerBackedSessionId(sessionId) || !requestRef.trim()) return false;
    try {
      if (!await submitAuthorityDecision({
        action: "deny",
        scope: options?.scope,
        decision: "denied",
        requestRef,
        sessionId,
      })) return false;
      return await get().refreshAuthorityApprovals(sessionId);
    } catch {
      return false;
    }
  },

  modifyAuthorityRequest: async (
    requestRef,
    alternative,
    sessionId = get().activeChatId,
  ) => {
    const normalizedAlternative = normalizedAuthorityAlternative(alternative);
    if (
      !isServerBackedSessionId(sessionId) ||
      !requestRef.trim() ||
      !normalizedAlternative
    ) return false;
    try {
      if (!await submitAuthorityDecision({
        action: "modify",
        alternative: normalizedAlternative,
        decision: "modified",
        requestRef,
        sessionId,
      })) return false;
      return await get().refreshAuthorityApprovals(sessionId);
    } catch {
      return false;
    }
  },

  queueMessage: async (text, controls = {}) => {
    const targetChatId = get().activeChatId;
    if (isDraftChatId(targetChatId)) {
      await get().sendMessage(text, controls);
      return;
    }
    const attachments = controls.attachments ?? [];
    try {
      const data = await api<SessionQueueView>("/session-queue", {
        method: "POST",
        body: JSON.stringify({
          chat_id: targetChatId,
          text,
          model: controls.model,
          content_parts: controls.contentParts,
          reasoning_effort: controls.reasoningEffort,
          access_mode: controls.accessMode,
          plan_mode: controls.planMode,
          attachments: attachments.map((attachment) => ({
            file_id: attachment.file_id,
          })),
        }),
      });
      if (get().activeChatId === targetChatId) {
        set({
          sessionQueue: data.queued_messages,
          status: { label: "ready", tone: "ok" },
        });
      }
      controls.onAccepted?.();
    } catch (error) {
      controls.onRejected?.(targetChatId);
      const hookBlocked = error instanceof Error && "code" in error && error.code === "hook_blocked";
      notifyError(error, hookBlocked ? `${appCopy.settings.hooks.blocked} · ${error.message}` : appCopy.interfaceFeedback.queueFailed, {
        id: `queue-message-${targetChatId}`,
      });
    }
  },

  updateQueuedMessage: async (queuedMessageId, text, controls = {}) => {
    const targetChatId = get().activeChatId;
    const attachments = controls.attachments ?? [];
    try {
      const data = await api<SessionQueueView>(
        `/session-queue/${encodeURIComponent(queuedMessageId)}`,
        {
          method: "PATCH",
          body: JSON.stringify({
            text,
            model: controls.model,
            content_parts: controls.contentParts,
            reasoning_effort: controls.reasoningEffort,
            access_mode: controls.accessMode,
            plan_mode: controls.planMode,
            attachments: attachments.map((attachment) => ({
              file_id: attachment.file_id,
            })),
          }),
        },
      );
      if (get().activeChatId === targetChatId)
        set({ sessionQueue: data.queued_messages });
      controls.onAccepted?.();
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.queueUpdateFailed, {
        id: `update-queued-message-${queuedMessageId}`,
      });
    }
  },

  sendQueuedMessageNow: async (queuedMessageId) => {
    const targetChatId = get().activeChatId;
    const data = await api<SessionQueueView>(
      `/session-queue/${encodeURIComponent(queuedMessageId)}/send-now`,
      { method: "POST", body: JSON.stringify({}) },
    );
    if (get().activeChatId === targetChatId)
      set({ sessionQueue: data.queued_messages });
  },

  deleteQueuedMessage: async (queuedMessageId) => {
    const targetChatId = get().activeChatId;
    set((state) => ({
      sessionQueue: state.sessionQueue.filter(
        (message) => message.id !== queuedMessageId,
      ),
    }));
    try {
      const data = await api<SessionQueueView>(
        `/session-queue/${encodeURIComponent(queuedMessageId)}`,
        { method: "DELETE" },
      );
      if (get().activeChatId === targetChatId)
        set({ sessionQueue: data.queued_messages });
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.queueDeleteFailed, {
        id: `delete-queued-message-${queuedMessageId}`,
      });
    }
  },

  sendMessage: async (text, controls = {}) => {
    if (get().liveConnectionLost) return;
    const dashboardTarget = controls.dashboardTarget;
    if (dashboardTarget?.sessionId) {
      try {
        const targets = await api<{ sessions: SessionSummary[] }>(`/project-sessions?project_id=${encodeURIComponent(dashboardTarget.projectId)}`);
        const target = targets.sessions.find((session) => session.id === dashboardTarget.sessionId);
        if (!target || target.project_id !== dashboardTarget.projectId || target.archived) throw new Error("Project conversation is unavailable.");
      } catch (error) { notifyError(error, appCopy.interfaceFeedback.sendFailed); return; }
    }
    const dashboardIsVisible = () => {
      const view = get().view;
      return view.kind === "project-dashboard" && view.projectId === dashboardTarget?.projectId;
    };
    if (get().liveConnectionLost) return;
    if (dashboardTarget && !dashboardIsVisible()) return;
    const clientMessageId = dashboardTarget?.clientMessageId ?? browserRandomId("client");
    const clientTurnId = clientTurnIdFromMessageId(clientMessageId);
    const attachments = controls.attachments ?? [];
    const messageTitle = text.trim() || attachments[0]?.safe_name || appCopy.interfaceFeedback.newChat;
    const startedAt = new Date().toISOString();
    const initialChatId = dashboardTarget ? dashboardTarget.sessionId ?? projectDraftId(dashboardTarget.projectId) : get().activeChatId;
    if (dashboardTarget) set({ activeChatId: initialChatId, messages: [], summary: null, turnProgress: {}, sessionView: null, sessionQueue: [] });
    const sendOperationId = `send-${clientMessageId}`;
    const initialDraft = isDraftChatId(initialChatId)
      ? draftSessionTarget(get().navigation, initialChatId)
      : null;
    const optimisticStart: OptimisticSessionStart | null = initialDraft
      ? {
          id: optimisticSessionId(clientMessageId),
          kind: initialDraft.kind ?? "chat",
          projectId: initialDraft.projectId,
          title: titleFromPrompt(messageTitle),
          statusLabel: appCopy.sidebar.newSessionStarting,
          startedAt,
          controls: draftSessionControls(controls, get().settings),
        }
      : null;
    // A follow-up sent while a turn runs is shown as a queued record (in the
    // conversation, after the running turn) until the server queues it.
    const optimisticQueue = !optimisticStart && controls.queuePolicy === "enqueue_if_busy";
    set((state) => ({
      isSending: true,
      sendingChatId: optimisticStart?.id ?? initialChatId,
      sendingOperations: {
        ...state.sendingOperations,
        [sendOperationId]: optimisticStart?.id ?? initialChatId,
      },
      status: {
        label: optimisticStart?.statusLabel ?? "thinking",
        tone: "muted",
      },
      activeChatId: optimisticStart?.id ?? state.activeChatId,
      sessionInfoHeldChat: optimisticStart && state.sessionInfoHeldChat === state.activeChatId ? optimisticStart.id : state.sessionInfoHeldChat,
      view: optimisticStart && !dashboardTarget ? { kind: "session" } : state.view,
      navigation: optimisticStart
        ? navigationWithOptimisticSession(state.navigation, optimisticStart)
        : state.navigation,
      messages: optimisticStart
        ? [
            {
              id: clientMessageId,
              chat_id: optimisticStart.id,
              role: "user",
              text,
              attachments,
              content_parts: controls.contentParts,
              status: "pending",
              retryable: false,
              cursor: 0.5,
              created_at: startedAt,
              updated_at: startedAt,
            },
          ]
        : state.messages,
      turnProgress: optimisticStart ? {} : state.turnProgress,
      sessionView: optimisticStart ? null : state.sessionView,
      messageLoadPending: optimisticStart ? false : state.messageLoadPending,
      optimisticSessionStart: optimisticStart ?? state.optimisticSessionStart,
      summary: optimisticStart
        ? {
            session_id: optimisticStart.id,
            turn_state: "session_starting",
            latest_progress: {
              turn_id: clientTurnId,
              summary: appCopy.sidebar.newSessionStarting,
              state: "session_starting",
              updated_at: startedAt,
              safe_progress_rows: [],
            },
            artifacts: [],
            skills_used: [],
            worker_activity: [],
            work_streams: [],
          }
        : state.summary && !optimisticQueue
        ? {
            ...state.summary,
            turn_state: "thinking",
            latest_turn_subsession_result: undefined,
            latest_progress: {
              turn_id: clientTurnId,
              summary: appCopy.interfaceFeedback.thinking,
              state: "thinking",
              updated_at: startedAt,
              safe_progress_rows: [
                {
                  id: `thinking-${clientMessageId}`,
                  kind: "thinking",
                  state: "thinking",
                  safe_label: appCopy.interfaceFeedback.thinking,
                  created_at: startedAt,
                },
              ],
            },
          }
        : state.summary,
    }));
    let targetChatId = optimisticStart?.id ?? get().activeChatId;
    try {
      if (optimisticStart && initialDraft) {
        const session = await api<{ session: SessionSummary }>("/sessions", {
          method: "POST",
          body: JSON.stringify({
            kind: initialDraft.kind,
            project_id: initialDraft.projectId,
            ...(initialDraft.groupId ? { group_id: initialDraft.groupId } : {}),
            workspace_mode: initialDraft.kind === "project" ? controls.workspaceMode ?? "local" : "local",
            ...(controls.computerId ? { computer_id: controls.computerId } : {}),
            title: titleFromPrompt(messageTitle),
            initial_message: text,
          }),
        });
        const previousChatId = targetChatId;
        targetChatId = session.session.id;
        // The draft composer's choice becomes the conversation's controls before the
        // composer reads them for the new id; the message still carries it as well.
        if (optimisticStart.controls) {
          await api(`/sessions/${encodeURIComponent(targetChatId)}/controls`, {
            method: "PATCH", body: JSON.stringify(optimisticStart.controls),
          }).catch(() => undefined);
        }
        dashboardTarget?.onSessionCreated?.(targetChatId);
        set((state) => ({
          activeChatId:
            state.activeChatId === previousChatId
              ? targetChatId
              : state.activeChatId,
          sessionInfoHeldChat: state.sessionInfoHeldChat === previousChatId ? targetChatId : state.sessionInfoHeldChat,
          sendingChatId:
            state.sendingChatId === previousChatId
              ? targetChatId
              : state.sendingChatId,
          sendingOperations: {
            ...state.sendingOperations,
            [sendOperationId]: targetChatId,
          },
          view: dashboardTarget ? state.view : { kind: "session" },
          navigation: navigationReplacingOptimisticSession(
            state.navigation,
            previousChatId,
            session.session,
          ),
          messages: messagesWithChatId(
            state.messages,
            previousChatId,
            targetChatId,
          ),
          summary: summaryWithSessionId(
            state.summary,
            previousChatId,
            targetChatId,
          ),
          optimisticSessionStart:
            state.optimisticSessionStart?.id === previousChatId
              ? null
              : state.optimisticSessionStart,
        }));
        // Publish the persisted placement before waiting for message admission.
        await get().refreshNavigation();
      }
      if (optimisticQueue) {
        const settings = get().settings;
        set((state) => ({
          sessionQueue: [
            ...state.sessionQueue,
            {
              id: clientMessageId,
              client_message_id: clientMessageId,
              chat_id: targetChatId,
              text,
              attachments,
              content_parts: controls.contentParts,
              controls: {
                model: controls.model ?? settings.model,
                reasoning_effort: controls.reasoningEffort ?? settings.reasoning_effort,
                access_mode: controls.accessMode ?? settings.access_mode,
                plan_mode: controls.planMode ?? false,
              },
              state: "queued",
              cursor: Number.MAX_SAFE_INTEGER,
              created_at: startedAt,
              updated_at: startedAt,
            },
          ],
        }));
      } else if (!optimisticStart) {
        const optimisticCursor =
          Math.max(
            0,
            ...get().messages.map((message) => Number(message.cursor ?? 0)),
          ) + 0.5;
        const optimisticCreatedAt = new Date().toISOString();
        set((state) => ({
          messages: mergeMessages(state.messages, [
            {
              id: clientMessageId,
              chat_id: targetChatId,
              role: "user",
              text,
              attachments,
              content_parts: controls.contentParts,
              status: "pending",
              retryable: false,
              cursor: optimisticCursor,
              created_at: optimisticCreatedAt,
              updated_at: optimisticCreatedAt,
            },
          ]),
        }));
      }
      const result = await api<{
        accepted?: MessageRecord;
        queued?: QueuedMessageRecord;
        replies?: MessageRecord[];
        reply?: MessageRecord;
      }>("/messages", {
        method: "POST",
        body: JSON.stringify({
          chat_id: targetChatId,
          ...(dashboardTarget ? { expected_project_id: dashboardTarget.projectId } : {}),
          text,
          client_message_id: clientMessageId,
          content_parts: controls.contentParts,
          image_edit: controls.imageEdit,
          model: controls.model,
          reasoning_effort: controls.reasoningEffort,
          access_mode: controls.accessMode,
          plan_mode: controls.planMode,
          queue_policy: controls.queuePolicy,
          attachments: attachments.map((attachment) => ({
            file_id: attachment.file_id,
          })),
        }),
      });
      if (result.queued && !result.accepted) {
        controls.onAccepted?.();
        if (dashboardTarget && dashboardIsVisible() && get().activeChatId === targetChatId) set({ view: { kind: "session" } });
        set((state) => state.activeChatId !== targetChatId ? state : ({
          messages: state.messages.filter(
            (message) => message.id !== clientMessageId,
          ),
          sessionQueue: [
            ...state.sessionQueue.filter((record) => record.id !== clientMessageId),
            result.queued!,
          ],
        }));
        await get().refreshSessionQueue(targetChatId);
        set({ status: { label: "ready", tone: "ok" } });
        return;
      }
      if (!result.accepted) {
        throw new Error("Message send returned no accepted message.");
      }
      const accepted = result.accepted;
      if (accepted.turn_id) controls.onImageEditAccepted?.(accepted.turn_id);
      controls.onAccepted?.();
      if (dashboardTarget && dashboardIsVisible() && get().activeChatId === targetChatId) set({ view: { kind: "session" } });
      const replies = result.replies ?? (result.reply ? [result.reply] : []);
      const hasImmediateAssistantReply = replies.length > 0;
      set((state) => {
        if (state.activeChatId !== targetChatId) return state;
        const mergedMessages = mergeMessages(
          state.messages.filter((message) => message.id !== clientMessageId),
          [accepted, ...replies],
        );
        const prunedTurnProgress = pruneReplacedClientTurnProgress(
          state.turnProgress,
          mergedMessages,
        );
        const messages = freezeMessageWorkBlocks(
          mergedMessages,
          prunedTurnProgress,
        );
        const completedSendState = hasImmediateAssistantReply
          ? completedSendingOperationState(state, sendOperationId)
          : null;
        const summary = hasImmediateAssistantReply
          ? summaryAfterImmediateAssistantReply(state.summary, replies)
          : state.summary;
        return {
          messages: messageRecordsEqual(state.messages, messages)
            ? state.messages
            : messages,
          summary: structurallyEqual(state.summary, summary)
            ? state.summary
            : summary,
          turnProgress: structurallyEqual(
            state.turnProgress,
            prunedTurnProgress,
          )
            ? state.turnProgress
            : prunedTurnProgress,
          ...(completedSendState ?? {}),
          ...(optimisticQueue
            ? { sessionQueue: state.sessionQueue.filter((record) => record.id !== clientMessageId) }
            : {}),
        };
      });
      await get().refreshNavigation();
      await get().refreshSessionSummary(targetChatId);
      await get().refreshSessionQueue(targetChatId);
      if (!hasImmediateAssistantReply) await get().reloadMessages(targetChatId);
      set({ status: { label: "ready", tone: "ok" } });
    } catch (error) {
      markComputerUnreachable(findSessionSummary(get().navigation, targetChatId)?.computer_id ?? controls.computerId, error);
      if (isServerBackedSessionId(targetChatId)) {
        await get().reloadMessages(targetChatId);
      }
      set((state) => ({
        activeChatId:
          optimisticStart && state.activeChatId === optimisticStart.id
            ? initialChatId
            : state.activeChatId,
        navigation: optimisticStart
          ? navigationWithoutOptimisticSession(state.navigation, optimisticStart.id)
          : state.navigation,
        messages: state.messages.filter(
          (message) => message.id !== clientMessageId,
        ),
        sessionQueue: state.sessionQueue.filter(
          (record) => record.id !== clientMessageId,
        ),
        summary:
          optimisticStart && state.summary?.session_id === optimisticStart.id
            ? null
            : state.summary,
        optimisticSessionStart:
          optimisticStart &&
          state.optimisticSessionStart?.id === optimisticStart.id
            ? null
            : state.optimisticSessionStart,
      }));
      controls.onRejected?.(targetChatId);
      const hookBlocked = error instanceof Error && "code" in error && error.code === "hook_blocked";
      notifyError(error, hookBlocked ? `${appCopy.settings.hooks.blocked} · ${error.message}` : appCopy.interfaceFeedback.sendFailed, {
        id: `send-message-${targetChatId}`,
      });
      set({ status: { label: "ready", tone: "ok" } });
    } finally {
      set((state) => {
        return {
          ...completedSendingOperationState(state, sendOperationId),
        };
      });
    }
  },

  cancelActiveTurn: async () => {
    const activeChatId = get().activeChatId;
    const settleStoppingStatus = () => {
      set((state) =>
        state.status.label === "stopping"
          ? { status: { label: "ready", tone: "ok" } }
          : state,
      );
    };
    const readCanonicalActiveTurn = () => {
      const sessionView = get().sessionView;
      return sessionView?.session_id === activeChatId
        ? sessionView.active_turn
        : null;
    };
    let activeTurn = readCanonicalActiveTurn();
    const requiresRefresh =
      !activeTurn ||
      !activeTurn.id ||
      !activeTurn.cancellable ||
      !ACTIVE_TURN_STATES.has(activeTurn.state);
    if (requiresRefresh) {
      set({ status: { label: "stopping", tone: "muted" } });
      const refreshed = await get().refreshSessionView(activeChatId);
      if (get().activeChatId !== activeChatId) {
        settleStoppingStatus();
        return;
      }
      if (!refreshed) {
        notifyError(new Error("Session view refresh failed."), appCopy.interfaceFeedback.stopFailed, {
          id: "turn-stop",
        });
        set({ status: { label: "ready", tone: "ok" } });
        return;
      }
      activeTurn = readCanonicalActiveTurn();
    }
    if (
      !activeTurn ||
      !activeTurn.id ||
      !activeTurn.cancellable ||
      !ACTIVE_TURN_STATES.has(activeTurn.state)
    ) {
      if (requiresRefresh) set({ status: { label: "ready", tone: "ok" } });
      return;
    }
    const turnId = activeTurn.id;
    if (!requiresRefresh) set({ status: { label: "stopping", tone: "muted" } });
    try {
      await api(`/turns/${encodeURIComponent(turnId)}/cancel`, {
        method: "POST",
        body: JSON.stringify({}),
      });
      if (get().activeChatId !== activeChatId) {
        settleStoppingStatus();
        return;
      }
      await get().reloadMessages(activeChatId);
      if (get().activeChatId !== activeChatId) {
        settleStoppingStatus();
        return;
      }
      set((state) => {
        const cancelled = finishVisibleCancellation(
          state,
          activeChatId,
          turnId,
        );
        return {
          ...cancelled,
          sessionMessageViews: upsertCompleteSessionView(
            state.sessionMessageViews,
            completeSessionView(
              activeChatId,
              cancelled.messages,
              cancelled.turnProgress,
            ),
          ),
          status: { label: "ready", tone: "ok" },
        };
      });
    } catch (error) {
      if (get().activeChatId === activeChatId) {
        notifyError(error, appCopy.interfaceFeedback.stopFailed, { id: "turn-stop" });
        set({ status: { label: "ready", tone: "ok" } });
      } else {
        settleStoppingStatus();
      }
    }
  },

  createScratchProject: async (displayName) => {
    set({
      creatingProject: true,
      status: { label: "creating project", tone: "muted" },
    });
    try {
      const result = await api<{ project: ProjectSummary }>("/projects", {
        method: "POST",
        body: JSON.stringify({
          source: "scratch",
          display_name: displayName.trim(),
        }),
      });
      await get().refreshNavigation();
      get().openNewProjectChat(result.project.id);
      set({ messages: [], status: { label: "ready", tone: "ok" } });
      return true;
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.projectCreationFailed, { id: "project-create" });
      set({ status: { label: "ready", tone: "ok" } });
      return false;
    } finally {
      set({ creatingProject: false });
    }
  },

  createProjectFromExistingFolder: async (selection, displayName) => {
    set({
      creatingProject: true,
      status: { label: "creating project", tone: "muted" },
    });
    try {
      const result = await api<{ project: ProjectSummary }>("/projects", {
        method: "POST",
        body: JSON.stringify({
          source: selection.workspace_path !== undefined ? "workspace_folder" : "existing_folder",
          display_name: displayName.trim(),
          ...(selection.workspace_path !== undefined
            ? { workspace_path: selection.workspace_path }
            : { folder_selection_token: selection.folder_selection_token }),
        }),
      });
      await get().refreshNavigation();
      get().openNewProjectChat(result.project.id);
      set({ messages: [], status: { label: "ready", tone: "ok" } });
      return true;
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.projectFolderFailed, { id: "project-folder" });
      set({ status: { label: "ready", tone: "ok" } });
      return false;
    } finally {
      set({ creatingProject: false });
    }
  },

  runProjectAction: async (project, action) => {
    try {
      if (action === "rename") {
        set({ renameProject: project });
      } else if (action === "pin") {
        await api(`/projects/${encodeURIComponent(project.id)}/pin`, {
          method: "POST",
          body: JSON.stringify({ pinned: !project.pinned }),
        });
      } else if (action === "archive") {
        if (
          !await confirmAction(
            appCopy.sidebar.projectArchiveConfirm(project.display_name),
            { title: appCopy.space.archive, confirmLabel: appCopy.space.archive },
          )
        )
          return;
        await api(`/projects/${encodeURIComponent(project.id)}/archive`, {
          method: "POST",
          body: JSON.stringify({}),
        });
      } else if (action === "delete") {
        if (
          !await confirmAction(
            appCopy.sidebar.projectDeleteConfirm(project.display_name),
            { title: appCopy.common.delete, confirmLabel: appCopy.common.delete, destructive: true },
          )
        )
          return;
        await api(
          `/projects/${encodeURIComponent(project.id)}?permanent=true`,
          {
            method: "DELETE",
          },
        );
      }
      await get().refreshNavigation();
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.projectActionFailed, {
        id: `project-action-${project.id}`,
      });
      set({ status: { label: "ready", tone: "ok" } });
    }
  },

  resetGeneralConversation: (eventId) => {
    if (eventId <= lastGeneralClearEvent) return;
    lastGeneralClearEvent = eventId;
    generalChatCleared();
    latestSessionViewRequestByChat.delete("general");
    void clearCachedMessageList("general");
    set((state) => forgottenSessionPatch(state, "general"));
  },
  forgetDeletedSession: (chatId) => {
    latestSessionViewRequestByChat.delete(chatId);
    void clearCachedMessageList(chatId);
    set((state) => ({
      ...forgottenSessionPatch(state, chatId),
      ...(state.activeChatId === chatId ? {
        activeChatId: "draft:chat", activeChatTitle: undefined, sessionInfoHeldChat: null,
        observerSessionId: null, observerTargetTurnId: null, observerHistory: [],
      } : {}),
    }));
  },
  runSessionAction: async (session, action) => {
    try {
      if (action === "rename") {
        set({ renameSession: session });
      } else if (action === "archive") {
        await api(`/sessions/${encodeURIComponent(session.id)}/archive`, {
          method: "POST",
          body: JSON.stringify({}),
        });
        await get().refreshNavigation();
        if (get().activeChatId === session.id) get().openNewChat();
      }
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.sessionActionFailed, {
        id: `session-action-${session.id}`,
      });
      set({ status: { label: "ready", tone: "ok" } });
    }
  },

  submitProjectRename: async (project, displayName) => {
    const nextName = displayName.trim();
    if (!nextName) return;
    try {
      await api(`/projects/${encodeURIComponent(project.id)}`, {
        method: "PATCH",
        body: JSON.stringify({ display_name: nextName }),
      });
      await get().refreshNavigation();
      set({
        renameProject: null,
        status: { label: "project renamed", tone: "ok" },
      });
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.renameFailed, {
        id: `project-rename-${project.id}`,
      });
      set({ status: { label: "ready", tone: "ok" } });
    }
  },

  submitSessionRename: async (session, title) => {
    const nextTitle = title.trim();
    if (!nextTitle) return;
    try {
      await api(`/sessions/${encodeURIComponent(session.id)}`, {
        method: "PATCH",
        body: JSON.stringify({ title: nextTitle }),
      });
      await get().refreshNavigation();
      set({
        renameSession: null,
        status: { label: "session renamed", tone: "ok" },
      });
    } catch (error) {
      notifyError(error, appCopy.interfaceFeedback.renameFailed, {
        id: `session-rename-${session.id}`,
      });
      set({ status: { label: "ready", tone: "ok" } });
    }
  },

  retryTurn: async (turnId) => {
    set({
      retryingTurnId: turnId,
      status: { label: "retrying", tone: "muted" },
    });
    try {
      const result = await api<{
        replies?: MessageRecord[];
        reply?: MessageRecord;
      }>(`/turns/${encodeURIComponent(turnId)}/retry`, {
        method: "POST",
        body: JSON.stringify({}),
      });
      set((state) => ({
        messages: mergeMessages(
          state.messages.filter(
            (message) =>
              message.turn_id !== turnId || message.role !== "assistant",
          ),
          result.replies ?? (result.reply ? [result.reply] : []),
        ),
      }));
      await get().reloadMessages(get().activeChatId);
      await get().refreshNavigation();
      await get().refreshSessionSummary(get().activeChatId);
      set({ status: { label: "ready", tone: "ok" } });
    } catch (error) {
      await get().reloadMessages(get().activeChatId);
      notifyError(error, appCopy.interfaceFeedback.retryFailed, { id: `turn-retry-${turnId}` });
      set({ status: { label: "ready", tone: "ok" } });
    } finally {
      set({ retryingTurnId: null });
    }
  },

  retryTurnWithCurrentControls: async (turnId, controls) => {
    set({
      retryingTurnId: turnId,
      status: { label: "retrying with current settings", tone: "muted" },
    });
    try {
      await api(`/turns/${encodeURIComponent(turnId)}/retry-current`, {
        method: "POST",
        body: JSON.stringify({ model: controls.model, reasoning_effort: controls.reasoningEffort }),
      });
      await get().reloadMessages(get().activeChatId);
      await get().refreshNavigation();
      await get().refreshSessionSummary(get().activeChatId);
      set({ status: { label: "ready", tone: "ok" } });
    } catch (error) {
      await get().reloadMessages(get().activeChatId);
      notifyError(error, appCopy.interfaceFeedback.retryCurrentFailed, {
        id: `turn-retry-current-${turnId}`,
      });
      set({ status: { label: "ready", tone: "ok" } });
    } finally {
      set({ retryingTurnId: null });
    }
  },

  navigateCommandResult: (result) => {
    if (result.route.startsWith("session:")) {
      get().openSession(result.route.slice("session:".length));
    } else if (result.route.startsWith("project:")) {
      get().openNewProjectChat(result.route.slice("project:".length));
    } else if (result.route.startsWith("automation:")) {
      set({
        view: {
          kind: "automation-detail",
          automationId: result.route.slice("automation:".length),
        },
      });
    } else if (result.route.startsWith("settings:")) {
      get().openSettings(result.route.slice("settings:".length));
    }
    set({ commandOpen: false });
  },
}));

useButlerStore.subscribe((state, previousState) => {
  if (state.view !== previousState.view && typeof window !== "undefined") persistDocumentView(state.view);
  if (state.activeChatId !== previousState.activeChatId) {
    activeSessionGeneration += 1;
    // Session navigation/hydration re-projects the durable authority stack
    // for the newly active server-backed session (no-op for draft ids).
    void state.refreshAuthorityApprovals(state.activeChatId);
  }
});

useButlerStore.subscribe((state, previousState) => {
  if (state.sessionViews === previousState.sessionViews) return;
  const changedViews = Object.entries(state.sessionViews)
    .filter(([id, view]) => previousState.sessionViews[id] !== view)
    .map(([, view]) => view);
  const projectWorkspaceKinds = learnProjectWorkspaceKinds(
    state.projectWorkspaceKinds,
    changedViews,
  );
  if (projectWorkspaceKinds === state.projectWorkspaceKinds) return;
  writeCachedProjectWorkspaceKinds(projectWorkspaceKinds);
  useButlerStore.setState({ projectWorkspaceKinds });
});

// The latest Git answer wins: a project list that reports `git` replaces an
// older dashboard answer for that project.
useButlerStore.subscribe((state, previousState) => {
  if (state.navigation === previousState.navigation) return;
  const stale = Object.keys(state.projectDashboardGit).filter((projectId) =>
    reportedGitRepo(state.navigation.projects.find((project) => project.id === projectId)) !== undefined);
  if (!stale.length) return;
  const projectDashboardGit = { ...state.projectDashboardGit };
  for (const projectId of stale) delete projectDashboardGit[projectId];
  useButlerStore.setState({ projectDashboardGit });
});

export const selectIsGitProject =
  (projectId: string | undefined) => (state: ButlerStore) =>
    Boolean(projectId) && resolveGitProject({
      dashboard: state.projectDashboardGit[projectId!],
      listed: reportedGitRepo(state.navigation.projects.find((project) => project.id === projectId)),
      learned: state.projectWorkspaceKinds[projectId!],
    });
export const selectActiveChat = (state: ButlerStore) =>
  activeChatFromNavigation(state.navigation, state.activeChatId);
export const selectActiveSessionView = (state: ButlerStore) =>
  state.view.kind === "session";
export const selectViewTitle = (state: ButlerStore) =>
  activeTitleForView(state.view, selectActiveChat(state));
export const selectIsSettingsView = (state: ButlerStore) =>
  state.view.kind === "settings";
/** Only the projection fetched for the active session id is renderable. */
export const selectActiveAuthorityApprovals = (state: ButlerStore) =>
  state.authorityApprovals?.sessionId === state.activeChatId
    ? state.authorityApprovals.cards
    : EMPTY_AUTHORITY_APPROVAL_CARDS;
import { confirmAction } from "./confirmation.ts";
