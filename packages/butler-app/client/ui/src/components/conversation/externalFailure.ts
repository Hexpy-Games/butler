import { appCopy } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import type { MessageRecord } from "@/app/types.ts";

export function externalFailureAction(
  code?: string,
): { label: string; run: () => void } | null {
  if (code !== "external_agent_sign_in_required" && code !== "credential_vault_unavailable") return null;
  return {
    label: appCopy.conversation.failure.openSettings,
    run: () => void useButlerStore.getState().openSettings(code === "credential_vault_unavailable" ? "security" : "models"),
  };
}

export function failureReason(message: MessageRecord): string {
  const failure = appCopy.conversation.failure;
  if (message.safe_error_code === "external_agent_sign_in_required") {
    return failure.externalSignInRequired(message.text.trim());
  }
  if (message.safe_error_code === "credential_vault_unavailable") {
    return appCopy.butlerVault.lockedReason;
  }
  if (message.safe_error_code === "turn_interrupted") {
    return failure.interrupted;
  }
  return message.text.trim() || failure.fallbackReason;
}
