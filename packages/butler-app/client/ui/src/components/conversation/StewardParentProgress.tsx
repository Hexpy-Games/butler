import { useSessionViewSubscription } from "@/components/layout/hooks/useSessionViewSubscription.ts";
import { useAppLocale } from "@/app/copy.ts";
import { useState } from "react";
import { appCopy } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import {
  ButtonContainer,
  Collapsible,
  Eye,
  IconButton,
  MessageCard,
  NavListStatus,
  type NavListStatusKind,
  Play,
  RollingSwap,
  Typo,
} from "@/butler-ds";
import type { AnchoredStewardProgress } from "./stewardParentProgressProjection.ts";
import {
  effectiveStewardStatus,
  stewardStepProgressStatus,
  stewardCurrentActivityTitle,
} from "./stewardProgressPresentation.ts";
import { useWorkCardNarrow } from "./hooks/useWorkCardNarrow.ts";
import { workerActivityTitle } from "./workerActivityTitle.ts";
import { WorkBlockDetails } from "./WorkBlockDetails.tsx";
import { useWorkBlockExpanded } from "./workBlockExpansion.ts";
import { workBlockLatestStatus } from "./workBlockLatestStatus.ts";

/** The card's child (summary overlaid with its live session view) and its one-line latest status. */
export function useStewardCardState(progress: AnchoredStewardProgress) {
  const view = useButlerStore(state => state.sessionViews[progress.child.session_id]);
  const refresh = useButlerStore(state => state.refreshSessionObserver);
  useSessionViewSubscription(progress.child.session_id, refresh);
  const child = view ? { ...progress.child, active_turn: view.active_turn, latest_turn: view.latest_turn,
    status: view.status, plan: view.plan ?? progress.child.plan, approved_plan_total: view.approved_plan_total ?? progress.child.approved_plan_total,
    approved_plan_completed: view.approved_plan_completed ?? progress.child.approved_plan_completed, waiting_for_children: view.waiting_for_children } : progress.child;
  const rows = (child.active_turn ?? child.latest_turn)?.progress?.safe_progress_rows ?? progress.rows;
  const turn = child.active_turn ?? child.latest_turn;
  const live = Boolean(child.active_turn || child.waiting_for_children);
  const activityLabel = workerActivityTitle(
    stewardCurrentActivityTitle(child),
    child.title,
  );
  const latestStatus = workBlockLatestStatus(rows, turn?.id, live, effectiveStewardStatus(child)) ?? activityLabel;
  return { view, child, rows, turn, live, latestStatus };
}

export function StewardParentProgress({
  progress,
}: {
  progress: AnchoredStewardProgress;
}) {
  useAppLocale();
  const { view, child, live, latestStatus } = useStewardCardState(progress);
  const [detailsOpen, toggleDetails] = useWorkBlockExpanded(child.session_id);
  const [card, setCard] = useState<HTMLDivElement | null>(null);
  const narrow = useWorkCardNarrow(card);
  const status = stewardStepProgressStatus(child, narrow);
  const settled = effectiveStewardStatus(child);
  // The status line already names the step under way.
  const stepNamed = child.plan?.actions.some(action => action.status === "active") ?? false;
  const mark = CARD_MARKS[settled] ?? (live ? CARD_MARKS.active : CARD_MARKS.idle);
  return (
    <MessageCard
      cardRef={setCard}
      aria-label={child.title}
      data-test-class="steward-parent-progress steward-parent-progress-card"
      role="region"
      icon={<NavListStatus status={mark!.status} />}
      tone={mark!.tone}
      title={child.title}
      detail={<>
        <Typo.Caption as="p" tone="secondary" truncate data-test-class="work-activity-disclosure-status">{status}</Typo.Caption>
        <Collapsible open={live && !stepNamed && !detailsOpen && latestStatus !== child.title}>
          <RollingSwap itemKey={latestStatus} motion={live}>
            <Typo.Caption as="p" tone="tertiary" truncate data-test-class="work-activity-tail-latest">{latestStatus}</Typo.Caption>
          </RollingSwap>
        </Collapsible>
      </>}
      headerLabel={appCopy.conversation.work.disclosureLabel(`${child.title}, ${status}`, latestStatus, 0)}
      expanded={detailsOpen}
      onToggle={toggleDetails}
      content="rows"
      actions={<StewardCardActions child={child} />}
    >
      <WorkBlockDetails live={live} sessionId={child.session_id} view={view} />
    </MessageCard>
  );
}

const CARD_MARKS: Record<string, { status: NavListStatusKind; tone: "neutral" | "accent" | "success" | "danger" }> = {
  active: { status: "in_progress", tone: "accent" },
  idle: { status: "planned", tone: "neutral" },
  delivered: { status: "done", tone: "success" },
  failed: { status: "blocked", tone: "danger" },
  cancelled: { status: "cancelled", tone: "neutral" },
};

function StewardCardActions({ child }: { child: AnchoredStewardProgress["child"] }) {
  const [resuming, setResuming] = useState(false);
  const openSessionObserver = useButlerStore(
    (state) => state.openSessionObserver,
  );
  const resumeObservedSteward = useButlerStore(
    (state) => state.resumeObservedSteward,
  );
  const turn = child.active_turn ?? child.latest_turn;
  return (
    <ButtonContainer size="icon-sm">
      {turn?.retryable && !child.active_turn && !child.result ? (
        <IconButton
          data-test-class="steward-resume-action"
          disabled={resuming}
          label={appCopy.conversation.work.resumeInterrupted}
          onClick={() => {
            setResuming(true);
            void resumeObservedSteward(child.relation.relation_id)
              .finally(() => setResuming(false));
          }}
        >
          <Play size="md" />
        </IconButton>
      ) : null}
      <IconButton
        data-test-class="steward-observer-action"
        label={appCopy.interfaceDetails.progressDetails}
        onClick={() => openSessionObserver(child.session_id)}
      >
        <Eye size="md" />
      </IconButton>
    </ButtonContainer>
  );
}
