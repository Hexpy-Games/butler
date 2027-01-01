import { useState } from "react";
import { useAppLocale } from "@/app/copy.ts";
import { appCopy, interfaceProgressLabel } from "@/app/copy.ts";
import { CircleAlert, IconSlot, NavAttentionBadge, Spinner, UnreadDot } from "@/butler-ds";
import { spaceActivity } from "@/app/space/activity";
import { useSessionUnread } from "@/app/space/unread";
import type { SessionSummary } from "@/app/types";
import { SpaceRowTime } from "./SpaceRowTime";

/**
 * The row's one trailing mark at rest: attention, then working, then unread, then its time.
 * `listed`: a two-line list row, which shows unread in its own gutter and names what waits.
 */
export function SpaceActivity({ session, running = false, attention = false, nested = false, listed = false, at }: { session?: SessionSummary; running?: boolean; attention?: boolean; nested?: boolean; listed?: boolean; at?: string }) {
  useAppLocale();
  const unread = useSessionUnread(session) && !listed;
  const activity = attention ? "attention" : running ? "working" : spaceActivity(session, nested);
  // The dot keeps the slot until its exit fade ends; then the time returns.
  const [dot, setDot] = useState(unread);
  if (dot !== unread && (unread || activity)) setDot(unread);
  if (!activity) {
    if (unread || dot) return <UnreadDot label={appCopy.space.unread} present={unread} onExitComplete={() => setDot(false)} />;
    return at ? <SpaceRowTime at={at} /> : null;
  }
  const waits = activity === "attention" && (attention || session?.attention_required || session?.active_turn_state === "waiting_for_form");
  if (listed && waits) return <NavAttentionBadge>{appCopy.space.attention}</NavAttentionBadge>;
  return (
    <IconSlot
      size="sidebar"
      minHeight="line"
      passive
      role="status"
      aria-label={
        (activity === "attention" && (attention || session?.attention_required) ? appCopy.space.attention : interfaceProgressLabel({ safe_label: session?.safe_status_label ?? "", interface_content: session?.safe_status_content, interface_label_key: session?.safe_status_label_key, interface_label_parameters: session?.safe_status_label_parameters })) ||
        (activity === "working" ? appCopy.space.working : appCopy.space.attention)
      }
    >
      {activity === "working" ? (
        <Spinner />
      ) : (
        <CircleAlert />
      )}
    </IconSlot>
  );
}
