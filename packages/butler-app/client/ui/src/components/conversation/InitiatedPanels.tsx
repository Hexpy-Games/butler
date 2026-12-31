import { useEffect, useState } from "react";
import { useDecision } from "./useInitiatedDecision.ts";
import { CanonHold, CanonTakeHere } from "./CanonDecisionPanels.tsx";
import { api } from "@/app/api";
import { appCopy, useAppLocale } from "@/app/copy";
import { initiatedAction, initiatedTiming } from "@/app/initiatedAction";
import type { InitiatedOrigin, PatternCandidate, PatternProposalPanel, SchedulePausePanel } from "@/app/initiatedTypes";
import { useButlerStore } from "@/app/store";
import { Button, ButtonContainer, Clock3, ComposerDecisionPanel, Clickable, MessageCard, MessageSquare, Stack, Typo } from "@/butler-ds";
import { patternMeta } from "../settings/hooks/usePatterns";

export function InitiatedPanels({ origin }: { origin?: InitiatedOrigin }) {
  const panel = origin?.panel;
  if (panel?.kind === "pattern_proposal") return panel.candidates.map(candidate =>
    <Proposal key={candidate.pattern_id} panel={panel} candidate={candidate} />);
  if (panel?.kind === "schedule_pause") return <Pause panel={panel} />;
  if (panel?.kind === "canon_hold") return <CanonHold panel={panel} />;
  if (panel?.kind === "canon_take_here") return <CanonTakeHere panel={panel} />;
  return null;
}

export function openSchedule(id?: string) {
  const store = useButlerStore.getState();
  if (id) store.setView({ kind: "automation-detail", automationId: id });
  else store.openSettings("memory");
}

function DecisionActions({ busy, onDecide, onMute }: { busy: boolean; onDecide: (accept: boolean) => void; onMute?: () => void }) {
  const copy = appCopy.conversation.initiated;
  return <ButtonContainer size="sm" justify="end">
    {onMute && <Button size="sm" variant="ghost" disabled={busy} onClick={onMute}>{copy.dontSuggest}</Button>}
    <Button size="sm" variant="secondary" disabled={busy} onClick={() => onDecide(false)}>{copy.noThanks}</Button>
    <Button size="sm" disabled={busy} onClick={() => onDecide(true)}>{copy.soundsGood}</Button>
  </ButtonContainer>;
}

type ProposalDecision = "accepted" | "declined" | "muted";

async function decideProposal(panel: PatternProposalPanel, candidate: PatternCandidate, decision: ProposalDecision) {
  const view = await api<{ revision: number }>("/memory/pattern-proposals");
  await api(`/memory/pattern-proposals/${encodeURIComponent(panel.bundle_id)}`, { method: "POST", body: JSON.stringify({
    pattern_id: candidate.pattern_id, decision, expected_revision: view.revision,
  }) });
}

function ProposalActions({ panel, candidate }: { panel: PatternProposalPanel; candidate: PatternCandidate }) {
  const decision = useDecision();
  const decide = (value: ProposalDecision) => { void decision.run(() => decideProposal(panel, candidate, value),
    () => useButlerStore.getState().refreshSessionView("general")); };
  return <DecisionActions busy={decision.busy} onDecide={accept => decide(accept ? "accepted" : "declined")}
    onMute={candidate.topic?.trim() ? () => decide("muted") : undefined} />;
}

function Proposal({ panel, candidate }: { panel: PatternProposalPanel; candidate: PatternCandidate }) {
  useAppLocale();
  const copy = appCopy.conversation.initiated;
  if (candidate.conversation) return <StartedConversation conversation={candidate.conversation} />;
  if (candidate.state === "muted") return <SettledSuggestion text={copy.mutedTopic(candidate.topic || candidate.action.title)} />;
  return candidate.action.kind === "schedule" ? <ScheduleProposal panel={panel} candidate={{ ...candidate, action: candidate.action }} />
    : <OnceProposal panel={panel} candidate={candidate} />;
}

function ScheduleProposal({ panel, candidate }: { panel: PatternProposalPanel; candidate: PatternCandidate & { action: { kind: "schedule" } } }) {
  useAppLocale();
  const timezone = useButlerStore(state => state.settings.timezone);
  const [next, setNext] = useState<string>();
  const copy = appCopy.conversation.initiated;
  useEffect(() => {
    let alive = true;
    setNext(undefined);
    if (candidate.state === "accepted" && candidate.automation_id) {
      void api<{ automation: { next_run_at?: string } }>(`/automations/${encodeURIComponent(candidate.automation_id)}`)
        .then(value => { if (alive) setNext(value.automation.next_run_at); }).catch(() => undefined);
    }
    return () => { alive = false; };
  }, [candidate.state, candidate.automation_id]);
  const action = initiatedAction(candidate.action.title, candidate.action.schedule, timezone, candidate.state !== "accepted" || Boolean(next), next);
  if (candidate.state !== "pending") return <SettledSuggestion
    text={candidate.state === "accepted" ? copy.created(action) : copy.skipped(action)}
    automationId={candidate.state === "accepted" ? candidate.automation_id : undefined} />;
  return <ComposerDecisionPanel placement="conversation" icon={<Clock3 size="lg" />} data-test-class="initiated-proposal"
    title={candidate.action.title} details={[initiatedTiming(candidate.action.schedule, timezone, true), candidate.title, ...(candidate.evidence ? [patternMeta({ ...candidate, evidence: candidate.evidence, id: candidate.pattern_id })] : [])]}
    onOpen={() => openSchedule()}
    actions={<ProposalActions panel={panel} candidate={candidate} />} />;
}

function OnceProposal({ panel, candidate }: { panel: PatternProposalPanel; candidate: PatternCandidate }) {
  useAppLocale();
  const copy = appCopy.conversation.initiated;
  if (candidate.state !== "pending") return <SettledSuggestion
    text={candidate.state === "accepted" ? copy.onceAccepted(candidate.action.title) : copy.onceSkipped(candidate.action.title)} />;
  return <ProposalActions panel={panel} candidate={candidate} />;
}

function StartedConversation({ conversation }: { conversation: { session_id: string; title: string } }) {
  const copy = appCopy.conversation.initiated;
  return <MessageCard data-test-class="initiated-conversation" icon={<MessageSquare size="lg" />} title={conversation.title}
    headerLabel={copy.openConversation(conversation.title)}
    onOpen={() => useButlerStore.getState().openSession(conversation.session_id, conversation.title)} />;
}

function Pause({ panel }: { panel: SchedulePausePanel }) {
  useAppLocale();
  const timezone = useButlerStore(state => state.settings.timezone);
  const decision = useDecision();
  const copy = appCopy.conversation.initiated;
  const decide = (accept: boolean) => { void decision.run(() => api(`/automations/${encodeURIComponent(panel.automation_id)}/report-pause`, {
    method: "POST", body: JSON.stringify({ decision: accept ? "continue" : "stop" }),
  })); };
  const action = initiatedAction(panel.title, panel.schedule, timezone, false);
  if (panel.state !== "pending") return <SettledSuggestion
    text={panel.state === "continued" ? copy.continuing(action) : copy.paused(action)} automationId={panel.automation_id} />;
  return <ComposerDecisionPanel placement="conversation" icon={<Clock3 size="lg" />} data-test-class="initiated-pause"
    title={panel.title} details={[initiatedTiming(panel.schedule, timezone, false), copy.unopened(panel.unopened_count)]} onOpen={() => openSchedule(panel.automation_id)}
    actions={<DecisionActions busy={decision.busy} onDecide={decide} />} />;
}

function SettledSuggestion({ text, automationId }: { text: string; automationId?: string }) {
  const caption = <Typo.Caption as="span" tone="secondary" wrap="anywhere">{text}</Typo.Caption>;
  return <Stack gap="none" data-test-class="initiated-resolution">
    {automationId ? <Clickable variant="text" onClick={() => openSchedule(automationId)}>{caption}</Clickable> : caption}
  </Stack>;
}
