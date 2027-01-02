import type { SessionImportResult } from "../settings/sessionImportApi";

type ConversationCounts = Extract<SessionImportResult, { kind: "import" }>;

export function mergeConversationCounts(latest: ConversationCounts, earlier?: ConversationCounts): ConversationCounts {
  if (!earlier) return latest;
  return {
    ...latest,
    imported: latest.imported + earlier.imported,
    new_projects: latest.new_projects + earlier.new_projects,
    already_there: Math.max(0, latest.already_there - earlier.imported),
  };
}
