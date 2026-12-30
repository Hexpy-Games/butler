import { getAppCopy, getAppLocale, type AppLocale } from "@/app/copy.ts";
import { formatClock } from "@/app/formatClock";
import type { MessageRecord } from "@/app/types.ts";

export interface AssistantFooterMeta {
  durationLabel: string | null;
  timeLabel: string | null;
  completedAtIso: string | null;
}

export const footerMetaEqual = (a: AssistantFooterMeta | null, b: AssistantFooterMeta | null) =>
  a === b || (!!a && !!b && a.durationLabel === b.durationLabel && a.timeLabel === b.timeLabel && a.completedAtIso === b.completedAtIso);

export function buildAssistantFooterMetaById(
  messages: MessageRecord[],
  locale: AppLocale = getAppLocale(),
): Map<string, AssistantFooterMeta> {
  const metaById = new Map<string, AssistantFooterMeta>();
  for (let index = 0; index < messages.length; index += 1) {
    const message = messages[index];
    if (!message || message.role !== "assistant") continue;
    metaById.set(
      message.id,
      assistantFooterMeta(message, findTurnUserMessage(messages, index, message.turn_id), locale),
    );
  }
  return metaById;
}

function assistantFooterMeta(
  message: MessageRecord,
  userMessage: MessageRecord | undefined,
  locale: AppLocale,
): AssistantFooterMeta {
  const completedAt = parseMessageDate(message.updated_at ?? message.created_at);
  const startedAt = parseMessageDate(userMessage?.created_at ?? message.turn_started_at);
  return {
    durationLabel:
      message.turn_id && completedAt && startedAt
        ? formatWorkedDuration(completedAt.getTime() - startedAt.getTime(), locale)
        : null,
    timeLabel: completedAt ? formatClock(completedAt, locale) : null,
    completedAtIso: completedAt?.toISOString() ?? null,
  };
}

function findTurnUserMessage(
  messages: MessageRecord[],
  messageIndex: number,
  turnId?: string,
): MessageRecord | undefined {
  if (!turnId) return undefined;
  for (let index = messageIndex - 1; index >= 0; index -= 1) {
    const candidate = messages[index];
    if (!candidate || candidate.role !== "user") continue;
    if (candidate.turn_id === turnId) return candidate;
  }
  return undefined;
}

function parseMessageDate(value?: string): Date | null {
  if (!value) return null;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

function formatWorkedDuration(milliseconds: number, locale: AppLocale): string {
  const totalSeconds = Math.max(0, Math.round(milliseconds / 1000));
  return getAppCopy(locale).interfaceTemplates.workedDuration(totalSeconds);
}
