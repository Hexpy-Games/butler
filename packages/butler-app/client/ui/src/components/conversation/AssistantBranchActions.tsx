import { createContext, useContext } from "react";
import type { MessageRecord } from "@/app/types.ts";
import { BranchMessageActions } from "./BranchMessageActions";

const BRANCHABLE_STATUSES = ["delivered", "completed", "sent"];
export const BranchProjectContext = createContext<string | null>(null);

/**
 * Branch actions for a settled answer in `general` or a project session. From
 * a project session the new conversation stays in that project.
 */
export function useAssistantBranchActions(message: MessageRecord, live = false) {
  const sessionId = message.chat_id ?? "";
  const projectId = useContext(BranchProjectContext);
  const settled = Boolean(message.text.trim()) &&
    (!message.status || BRANCHABLE_STATUSES.includes(message.status));
  if (message.role !== "assistant" || live || !settled ||
    message.initiated?.kind === "approval_needed" || message.initiated?.kind === "work_failed" ||
    (sessionId !== "general" && !projectId)) return null;
  return { sessionId, messageId: message.id, projectId };
}

export function AssistantBranchActions({ message }: { message: MessageRecord }) {
  const branch = useAssistantBranchActions(message);
  return branch && <BranchMessageActions {...branch} />;
}
