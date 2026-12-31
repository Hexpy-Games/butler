import type { AppLocale, MobileCopy } from "../../../butler-i18n/src/index.ts";
import type { SessionSummary } from "../../../butler-protocol/src/index.ts";
import { progressRowLabel } from "./workStatus";

export function sessionMark(s: SessionSummary): "attention" | "working" | "unread" | null {
  if (s.attention_required) return "attention";
  if (s.running_delegated_work || ["queued", "accepted", "thinking", "streaming", "waiting_for_form",
    "waiting_for_tool", "cancelling", "retrying"].includes(s.active_turn_state ?? "")) return "working";
  return s.unread ? "unread" : null;
}

/** A home row's line: the status while it works or waits, otherwise where it runs. */
export function sessionSubtitle(s: SessionSummary, computerName: string | undefined,
  copy: Pick<MobileCopy["conversations"], "working" | "needsAttention">, removedComputer: string, locale: AppLocale): string {
  const mark = sessionMark(s);
  if (mark === "working" || mark === "attention") {
    const progress = s.work_progress ? ` · ${s.work_progress.completed}/${s.work_progress.total}` : "";
    const status = s.safe_status_label !== undefined
      ? progressRowLabel({
        safe_label: s.safe_status_label,
        interface_content: s.safe_status_content,
        interface_label_key: s.safe_status_label_key,
        interface_label_parameters: s.safe_status_label_parameters,
      }, locale)
      : mark === "working" ? copy.working : copy.needsAttention;
    return status + progress;
  }
  return [s.computer_name ?? (s.computer_id ? removedComputer : computerName), s.branch].filter(Boolean).join(" · ");
}

export function timeLabel(iso: string, locale: string, now: Date): string {
  const date = new Date(iso);
  return date.toDateString() === now.toDateString()
    ? date.toLocaleTimeString(locale, { hour: "numeric", minute: "2-digit" })
    : date.toLocaleDateString(locale, { month: "numeric", day: "numeric" });
}

export function titleFromPrompt(text: string, fallback: string): string {
  const firstLine = text.trim().split(/\r?\n/u)[0] ?? "";
  const collapsed = firstLine.replace(/\s+/gu, " ").trim();
  if (!collapsed) return fallback;
  return collapsed.length > 48 ? `${collapsed.slice(0, 45)}...` : collapsed;
}
