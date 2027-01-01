import type { PendingAsk } from "@/app/pendingAsks.ts";
import { appCopy } from "@/app/copy.ts";
import { relativeAge } from "@/app/utils.ts";
import { useMinuteClock } from "@/app/space/minute-clock.ts";
import { openMessageSource } from "@/app/openMessageSource";
import { Clickable, IconSlot, MessageSquare, Notebook, ShieldQuestion, Stack, Typo } from "@/butler-ds";

export function PendingAskRows({ asks }: { asks: PendingAsk[] }) {
  useMinuteClock(asks.length > 0);
  return asks.map(ask => {
    const row = <Stack align="row" cross="start" gap="sm">
      <IconSlot size="md" minHeight="line" tone="secondary">
        {ask.kind === "approval" ? <ShieldQuestion size="md" /> : ask.kind === "canon_proposal" ? <Notebook size="md" /> : <MessageSquare size="md" />}
      </IconSlot>
      <Stack gap="xs">
        <Typo.Body wrap="anywhere">{ask.title}</Typo.Body>
        {ask.target_label && <Typo.Caption tone="secondary">{ask.target_label}</Typo.Caption>}
        <Typo.Caption tone="secondary">{askMeta(ask)}</Typo.Caption>
      </Stack>
    </Stack>;
    const messageId = ask.source_message_id;
    return messageId ? <Clickable variant="text" key={ask.ask_id} stretch
      onClick={() => void openMessageSource({ sessionId: ask.source_session_id, messageId })}>{row}</Clickable>
      : <div key={ask.ask_id}>{row}</div>;
  });
}

function askMeta(ask: PendingAsk): string {
  const c = appCopy.sessionInfo;
  const time = relativeAge(ask.waiting_since);
  return [ask.kind === "approval" ? c.approval : ask.kind === "canon_proposal" ? appCopy.canon.epic : c.question, time, ask.deferred ? c.deferred : null].filter(Boolean).join(" · ");
}
