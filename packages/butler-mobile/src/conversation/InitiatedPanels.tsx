import { useEffect, useRef, useState } from "react";
import { router } from "expo-router";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { GatewayError, type GatewayClient } from "../../../butler-protocol/src/client/index.ts";
import type { ConversationMessage, PatternCandidate, PatternProposalPanel, SchedulePausePanel } from "../../../butler-protocol/src/conversation-contracts.ts";
import { Button, ButtonGroup, DecisionCard, icons, ListRow, showToast, Text, useTokens } from "@/ds";
import { AnimatedPressable, usePress } from "@/ds/internal/press";
import { useAppLocale } from "@/i18n";
import { initiatedActionText, patternMetaText } from "./initiated";
import { useConversation } from "./live";

export function InitiatedPanels({ initiated, onReload }: { initiated?: ConversationMessage["initiated"]; onReload?: () => void }) {
  const panel = initiated?.panel;
  switch (panel?.kind) {
    case "pattern_proposal":
      return panel.candidates.map(candidate =>
        <Proposal key={candidate.pattern_id} panel={panel} candidate={candidate} onReload={onReload} />);
    case "schedule_pause":
      return <Pause panel={panel} onReload={onReload} />;
    default:
      return null;
  }
}

function DecisionActions({ busy, onDecide, onMute }: { busy: boolean; onDecide: (accept: boolean) => void; onMute?: () => void }) {
  const copy = getAppCopy(useAppLocale()).conversation.initiated;
  if (onMute) return <ButtonGroup>
    <Button label={copy.soundsGood} disabled={busy} onPress={() => onDecide(true)} />
    <Button variant="secondary" label={copy.noThanks} disabled={busy} onPress={() => onDecide(false)} />
    <Button variant="ghost" label={copy.dontSuggest} disabled={busy} onPress={onMute} />
  </ButtonGroup>;
  return <ButtonGroup layout="pair">
    <Button variant="secondary" label={copy.noThanks} disabled={busy} onPress={() => onDecide(false)} />
    <Button label={copy.soundsGood} disabled={busy} onPress={() => onDecide(true)} />
  </ButtonGroup>;
}

function useDecision(onReload?: () => void) {
  const { client } = useConversation();
  const copy = getAppCopy(useAppLocale()).conversation.initiated;
  const [busy, setBusy] = useState(false);
  const inFlight = useRef(false);
  return { busy, run: async (action: (client: GatewayClient) => Promise<unknown>) => {
    if (!client || inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    try {
      await action(client);
    } catch (error) {
      const conflict = error instanceof GatewayError && error.status === 409;
      showToast({ message: conflict ? copy.alreadyHandled : copy.failed, tone: "error" });
      if (conflict) onReload?.();
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  } };
}

type ProposalDecision = "accepted" | "declined" | "muted";

type ProposalProps = {
  candidate: PatternCandidate;
  decide: (client: GatewayClient, decision: ProposalDecision) => Promise<void>;
  onReload?: () => void;
};

function ProposalActions({ candidate, decide, onReload }: ProposalProps) {
  const decision = useDecision(onReload);
  const run = (value: ProposalDecision) => { void decision.run(client => decide(client, value)); };
  return <DecisionActions busy={decision.busy} onDecide={accept => run(accept ? "accepted" : "declined")}
    onMute={candidate.topic?.trim() ? () => run("muted") : undefined} />;
}

function Proposal({ panel, candidate, onReload }: { panel: PatternProposalPanel; candidate: PatternCandidate; onReload?: () => void }) {
  const copy = getAppCopy(useAppLocale()).conversation.initiated;
  if (candidate.conversation) return <StartedConversation conversation={candidate.conversation} />;
  if (candidate.state === "muted") return <Settled text={copy.mutedTopic(candidate.topic || candidate.action.title)} />;
  const decide = async (client: GatewayClient, decision: ProposalDecision) => {
    const { revision } = await client.request<{ revision: number }>("/memory/pattern-proposals");
    await client.request(`/memory/pattern-proposals/${encodeURIComponent(panel.bundle_id)}`, {
      method: "POST", body: {
        pattern_id: candidate.pattern_id, decision, expected_revision: revision,
      },
    });
  };
  return candidate.action.kind === "schedule" ? <ScheduleProposal candidate={{ ...candidate, action: candidate.action }} decide={decide} onReload={onReload} />
    : <OnceProposal candidate={candidate} decide={decide} onReload={onReload} />;
}

function ScheduleProposal({ candidate, decide, onReload }: ProposalProps & { candidate: PatternCandidate & { action: { kind: "schedule" } } }) {
  const { client } = useConversation();
  const locale = useAppLocale();
  const appCopy = getAppCopy(locale);
  const copy = appCopy.conversation.initiated;
  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const [next, setNext] = useState<string>();
  useEffect(() => {
    let alive = true;
    setNext(undefined);
    if (client && candidate.state === "accepted" && candidate.automation_id) {
      void client.request<{ automation: { next_run_at?: string } }>(`/automations/${encodeURIComponent(candidate.automation_id)}`)
        .then(value => { if (alive) setNext(value.automation.next_run_at); }).catch(() => undefined);
    }
    return () => { alive = false; };
  }, [client, candidate.state, candidate.automation_id]);
  const action = initiatedActionText(appCopy, locale, candidate.action.title, candidate.action.schedule, timeZone,
    candidate.state !== "accepted" || Boolean(next), next);
  if (candidate.state !== "pending") return <Settled
    text={candidate.state === "accepted" ? copy.created(action) : copy.skipped(action)}
    automationId={candidate.state === "accepted" ? candidate.automation_id : undefined} />;
  return <DecisionCard title={action}
    actions={<ProposalActions candidate={candidate} decide={decide} onReload={onReload} />}>
    <Text tone="secondary">{candidate.title}</Text>
    {candidate.evidence ? <Text tone="secondary">{patternMetaText(appCopy, candidate.evidence, new Date())}</Text> : null}
  </DecisionCard>;
}

function OnceProposal({ candidate, decide, onReload }: ProposalProps) {
  const copy = getAppCopy(useAppLocale()).conversation.initiated;
  if (candidate.state !== "pending") return <Settled
    text={candidate.state === "accepted" ? copy.onceAccepted(candidate.action.title) : copy.onceSkipped(candidate.action.title)} />;
  return <ProposalActions candidate={candidate} decide={decide} onReload={onReload} />;
}

function StartedConversation({ conversation }: { conversation: { session_id: string; title: string } }) {
  const copy = getAppCopy(useAppLocale()).conversation.initiated;
  return <ListRow icon={icons.MessageSquare} title={conversation.title} navigates testID="initiated-conversation"
    accessibilityLabel={copy.openConversation(conversation.title)}
    onPress={() => router.push({ pathname: "/chat/[id]", params: { id: conversation.session_id, title: conversation.title } })} />;
}

function Pause({ panel, onReload }: { panel: SchedulePausePanel; onReload?: () => void }) {
  const locale = useAppLocale();
  const appCopy = getAppCopy(locale);
  const copy = appCopy.conversation.initiated;
  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const decision = useDecision(onReload);
  const decide = (accept: boolean) => {
    void decision.run(client => client.request(`/automations/${encodeURIComponent(panel.automation_id)}/report-pause`, {
      method: "POST", body: { decision: accept ? "continue" : "stop" },
    }));
  };
  const action = initiatedActionText(appCopy, locale, panel.title, panel.schedule, timeZone, false);
  if (panel.state !== "pending") return <Settled
    text={panel.state === "continued" ? copy.continuing(action) : copy.paused(action)} automationId={panel.automation_id} />;
  return <DecisionCard title={action}
    actions={<DecisionActions busy={decision.busy} onDecide={decide} />}>
    <Text tone="secondary">{copy.unopened(panel.unopened_count)}</Text>
  </DecisionCard>;
}

function Settled({ text, automationId }: { text: string; automationId?: string }) {
  const t = useTokens();
  const press = usePress({ scale: true });
  const caption = <Text variant="caption" tone="secondary">{text}</Text>;
  return automationId ? <AnimatedPressable accessibilityRole="link" {...press.handlers}
    onPress={() => router.push(`/automations/${encodeURIComponent(automationId)}`)}
    style={[press.scaleStyle, { opacity: press.opacity, boxShadow: press.focused ? t.shadow("--focus-ring") : undefined }]}>
    {caption}
  </AnimatedPressable> : caption;
}
