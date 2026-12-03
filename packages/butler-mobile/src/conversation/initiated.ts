import type { AppCopy, AppLocale } from "../../../butler-i18n/src/index.ts";
import type { InitiatedSchedule, PatternCandidate } from "../../../butler-protocol/src/conversation-contracts.ts";

/** A calendar date in the user's zone, advancing only to a matching local day. */
function firstDate(rule: InitiatedSchedule, timeZone: string, now: Date): Date {
  const fields = new Intl.DateTimeFormat("en-CA", { timeZone, year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" })
    .formatToParts(now);
  const part = (name: Intl.DateTimeFormatPartTypes) => Number(fields.find(field => field.type === name)?.value);
  const day = new Date(Date.UTC(part("year"), part("month") - 1, part("day")));
  const [hour, minute] = (rule.time ?? "00:00").split(":").map(Number);
  if (part("hour") * 3600 + part("minute") * 60 + part("second") > hour * 3600 + minute * 60) day.setUTCDate(day.getUTCDate() + 1);
  const weekdays = rule.type === "weekdays" ? [1, 2, 3, 4, 5] : rule.type === "weekly" ? rule.weekdays : undefined;
  if (weekdays?.length) while (!weekdays.includes(day.getUTCDay() || 7)) day.setUTCDate(day.getUTCDate() + 1);
  return day;
}

/** Local clock fields are formatted without applying a second timezone conversion. */
function initiatedFrequency(appCopy: AppCopy, locale: AppLocale, rule: InitiatedSchedule): string {
  const [hour, minute] = (rule.time ?? "00:00").split(":").map(Number);
  const time = new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit", hour12: true, timeZone: "UTC" })
    .format(new Date(Date.UTC(1970, 0, 1, hour, minute)));
  if (rule.type === "daily") return appCopy.conversation.initiated.dailyAt(time);
  if (rule.type === "weekdays") return appCopy.conversation.initiated.weekdaysAt(time);
  if (rule.type === "weekly") {
    const weekday = new Intl.DateTimeFormat(locale, { weekday: "long", timeZone: "UTC" });
    return appCopy.automations.weeklyAt((rule.weekdays ?? []).map(day => weekday.format(new Date(Date.UTC(2026, 5, day)))).join(", "), time);
  }
  return rule.type === "interval" ? appCopy.automations.interval : appCopy.automations.once;
}

export function initiatedActionText(appCopy: AppCopy, locale: AppLocale, title: string, schedule: InitiatedSchedule, timeZone: string, start: boolean, nextRun?: string, now = new Date()): string {
  const date = start ? new Intl.DateTimeFormat(locale, {
    month: "short", day: "numeric", timeZone: nextRun ? timeZone : "UTC",
  }).format(nextRun ? new Date(nextRun) : firstDate(schedule, timeZone, now)) : undefined;
  return appCopy.conversation.initiated.action(initiatedFrequency(appCopy, locale, schedule), title, date);
}

export function patternMetaText(appCopy: AppCopy, evidence: NonNullable<PatternCandidate["evidence"]>, now: Date): string {
  const copy = appCopy.settings.memory;
  const days = Math.max(1, Math.ceil((now.getTime() - Date.parse(evidence.first_at)) / 86_400_000));
  const weeks = Math.floor(days / 7);
  const span = days < 14 ? copy.patternDays(days) : weeks < 9 ? copy.patternWeeks(weeks) : copy.patternMonths(Math.max(1, Math.floor(days / 30)));
  return `${span} · ${copy.patternCount(evidence.count)}`;
}
