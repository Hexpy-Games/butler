import type { AppCopy } from "../../butler-i18n/src/index.ts";
import type { ConversationMessage } from "./conversation-contracts.ts";

/** The line above a reply Butler started: `text` may truncate, `more` stays visible. */
export interface InitiatedCaption {
  text: string;
  more?: string;
}

/** What started a reply; null when nothing needs saying. */
export function initiatedCaption(copy: AppCopy, origin: ConversationMessage["initiated"]): InitiatedCaption | null {
  if (!origin) return null;
  const triggers = copy.conversation.initiated.triggers;
  const named = (kind?: string | null, name?: string | null, count = 1): InitiatedCaption | null => {
    if (!kind?.trim()) return null;
    if (!name?.trim()) return { text: kind };
    return { text: `${kind} · ${name}`, more: count > 1 ? copy.interfaceTemplates.more("", count - 1).trim() : undefined };
  };
  switch (origin.kind) {
    case "command_event": return named(triggers.command, origin.title, origin.count);
    case "schedule_report": return named(triggers.schedule, origin.automation_title);
    case "pattern_proposal": {
      const candidates = origin.panel?.kind === "pattern_proposal" ? origin.panel.candidates : [];
      // A schedule card, and an answered suggestion's line, already show the name.
      if (candidates.some(candidate => candidate.state !== "pending" || candidate.action.kind === "schedule")) return { text: triggers.suggestion };
      return named(triggers.suggestion, candidates[0]?.action.title, candidates.length);
    }
    case "pattern_start":
    case "pattern_run": return named(triggers.suggestion, origin.title);
    case "connector_event": return named(origin.label, origin.title, origin.count);
    case "work_result": return { text: triggers.work };
    case "canon_step": return {
      text: origin.plan_title ? copy.canon.queue.step(origin.plan_title, origin.epic_title ?? "")
        : copy.canon.queue.stepEpic(origin.epic_title ?? ""),
    };
    // The line or card itself says it.
    case "approval_needed":
    case "work_failed":
    case "schedule_pause":
    case "canon_hold":
    case "canon_take_here":
    case "command_limit": return null;
    default: return origin.label?.trim() ? { text: origin.label } : null;
  }
}
