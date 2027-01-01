import type { EpicCard } from "./canonApi.ts";
import type { SpaceRowData } from "./space/projection.ts";

/** A 과제 last changed when it was edited or when its conversation moved, whichever is newer. */
export function epicTime(epic: EpicCard, rows: Map<string, SpaceRowData>): string | undefined {
  const edited = epic.updated_at ? new Date(epic.updated_at).toISOString() : "";
  const talked = rows.get(`s:${epic.home_session_id}`)?.updatedAt ?? "";
  return (talked > edited ? talked : edited) || undefined;
}
export const latestEpicTime = (epics: EpicCard[], rows: Map<string, SpaceRowData>) =>
  epics.map(epic => epicTime(epic, rows) ?? "").reduce((last, at) => at > last ? at : last, "") || undefined;
