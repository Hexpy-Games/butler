import { useAppLocale } from "@/app/copy.ts";
import { Tag } from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import type { AppModelSummary } from "@/app/types.ts";

interface ModelAuthTagProps {
  model: AppModelSummary;
}

export function ModelAuthTag({ model }: ModelAuthTagProps) {
  useAppLocale();
  if (!model.auth_type) return null;
  const copy = appCopy.settings.modelManagement;
  const authLabel =
    model.auth_type === "chatgpt_codex" ? appCopy.chatgptCodex.name
      : model.auth_type === "chatgpt_oauth" ? copy.chatgptOauth : copy.apiKeyAuth;
  const label = model.credential_masked_value
    ? copy.authTag(authLabel, model.credential_masked_value)
    : authLabel;

  return <Tag ariaLabel={label}>{label}</Tag>;
}
