const pad = (value: number) => String(value).padStart(2, "0");

/** The next briefing time from now: whether it is still today, and the time as the language writes it. */
export function firstBriefing(times: string[], locale: string, now = new Date()) {
  const clock = `${pad(now.getHours())}:${pad(now.getMinutes())}`;
  const sorted = [...times].sort();
  const today = sorted.find((time) => time > clock);
  const [hour, minute] = (today ?? sorted[0]!).split(":").map(Number);
  const time = new Intl.DateTimeFormat(locale, { hour: "numeric", ...(minute ? { minute: "2-digit" as const } : {}) })
    .format(new Date(now.getFullYear(), now.getMonth(), now.getDate(), hour, minute));
  return { day: today ? "today" as const : "tomorrow" as const, time };
}
