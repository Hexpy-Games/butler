import { useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import { useMemo } from "react";
import { useMessageCopy } from "./useMessageCopy";
import { useLiveMessageId } from "./useLiveMessageId";
import { ACTIVE_TURN_STATES } from "@/app/constants.ts";
import {
  activeTurnProgressSnapshot,
  collapseAssistantAttempts,
  isWorkerVisibleInComposer,
  shouldShowTurnActivity,
} from "@/app/utils.ts";
import { visibleProgressRows } from "@/app/conversation-progress";
import type {
  MessageRecord,
  SessionSummaryView,
  TurnProgressSnapshot,
  WorkerActivitySummary,
} from "@/app/types.ts";
import { buildAssistantFooterMetaById } from "../messageFooterMeta";
import { anchoredStewardProgressByMessageId, type AnchoredStewardProgress } from "../stewardParentProgressProjection";

export function useMessageList(
  messages: MessageRecord[],
  summary: SessionSummaryView | null | undefined,
  turnProgress: Record<string, TurnProgressSnapshot>,
  isSending: boolean,
  live = true,
) {
  const copy = useMessageCopy();
  const liveSummary = live ? summary : null;
  const liveTurnProgress = live ? turnProgress : null;

  const visibleMessages = useMemo(
    () => collapseAssistantAttempts(messages),
    [messages],
  );
  const modelCatalog = useButlerStore((store) => store.modelCatalog);
  const firstExternalUserMessageId = useMemo(() => {
    const externalRefs = new Set<string>();
    for (const model of modelCatalog.registered_models ?? []) {
      if (model.external_cli) externalRefs.add(model.model_ref);
    }
    for (const model of modelCatalog.models ?? []) {
      if (model.external_cli) externalRefs.add(model.model_ref);
    }
    if (externalRefs.size === 0) return null;
    return (
      visibleMessages.find(
        (message) =>
          message.role === "user" &&
          Boolean(message.model_ref && externalRefs.has(message.model_ref)),
      )?.id ?? null
    );
  }, [modelCatalog, visibleMessages]);

  const locale = useAppLocale();
  const assistantFooterMetaById = useMemo(
    () => buildAssistantFooterMetaById(visibleMessages, locale),
    [locale, visibleMessages],
  );

  const anchoredStewardProgress = useMemo(
    () => anchoredStewardProgressByMessageId(visibleMessages, summary),
    [summary, visibleMessages],
  );
  const workers = (liveSummary?.worker_activity ?? []).filter(
    (worker): worker is WorkerActivitySummary =>
      Boolean(worker && isWorkerVisibleInComposer(worker)),
  );

  const activeSnapshot = useMemo(
    () => activeTurnProgressSnapshot(liveSummary, liveTurnProgress),
    [liveSummary, liveTurnProgress],
  );
  const activeTurn = Boolean(
    activeSnapshot ||
      (liveSummary?.turn_state && ACTIVE_TURN_STATES.has(liveSummary.turn_state)),
  );

  const progressSource = activeSnapshot?.safe_progress_rows ?? liveSummary?.latest_progress?.safe_progress_rows;
  const progressRows = useMemo(() => visibleProgressRows(progressSource ?? []), [progressSource]);
  const timelineProgressRows = progressRows.filter((row) => row.kind !== "todo");
  const hasTodoProgress = progressRows.length !== timelineProgressRows.length;
  const turnState =
    activeSnapshot?.state ??
    liveSummary?.latest_progress?.state ??
    liveSummary?.turn_state ??
    undefined;

  const showTurnActivity = shouldShowTurnActivity({
    activeTurn,
    hasTodoProgress,
    isSending: live && isSending,
    timelineProgressRowCount: timelineProgressRows.length,
    turnState,
  });

  const turnId = activeSnapshot?.turn_id ?? liveSummary?.latest_progress?.turn_id;
  const liveMessageId = useLiveMessageId(visibleMessages, turnId, showTurnActivity, progressRows, turnState);
  const separateTurnActivity = showTurnActivity && !liveMessageId;
  // Delegated work runs after Butler's own turn ended: its live Steward keeps the status row.
  const delegatedProgress = live && !separateTurnActivity && !activeTurn && !isSending
    ? liveDelegation(anchoredStewardProgress) : undefined;
  const itemCount = visibleMessages.length + (separateTurnActivity || delegatedProgress ? 1 : 0);

  return {
    visibleMessages,
    firstExternalUserMessageId,
    assistantFooterMetaById,
    workers,
    activeTurn,
    progressRows,
    turnState,
    turnStartedAt: activeSnapshot?.started_at,
    turnId,
    anchoredStewardProgress,
    showTurnActivity: separateTurnActivity || Boolean(delegatedProgress),
    delegatedProgress,
    liveMessageId,
    itemCount,
    ...copy,
  };
}

/** The newest anchored Steward child still working. */
function liveDelegation(progress: Map<string, AnchoredStewardProgress>): AnchoredStewardProgress | undefined {
  let newest: AnchoredStewardProgress | undefined;
  for (const entry of progress.values()) {
    const { child } = entry;
    if (child.terminal || !(child.active_turn || child.waiting_for_children)) continue;
    if (!newest || child.relation.ordinal > newest.child.relation.ordinal) newest = entry;
  }
  return newest;
}
