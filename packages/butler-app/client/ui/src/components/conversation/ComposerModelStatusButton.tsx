import { modelDisplayName } from "@/app/utils.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { AppModelSummary, ComposerModelState } from "@/app/types.ts";
import { Tooltip } from "@/butler-ds";
import { ComposerControlButton } from "./ComposerControlButton";

/** Why this model cannot answer now, from what the model catalog reports. */
function unavailableHint(model: AppModelSummary): string {
  const { minVersion, status } = appCopy.settings.mySubscriptions;
  const agent = (reason: string) => `${model.provider_label} · ${reason}`;
  switch (model.availability) {
    case "not_in_plan": return appCopy.chatgptPlan.notInPlanHint;
    case "plan_off": return appCopy.chatgptPlan.planOff;
    case "not_installed": return agent(status.not_installed);
    case "update_required": return agent(model.min_version ? minVersion(model.min_version) : status.update_required);
    case "sign_in_required":
      if (model.auth_type === "chatgpt_codex") return appCopy.chatgptCodex.again;
      if (model.auth_type === "chatgpt_oauth") return appCopy.chatgptPlan.signInAgainHint;
      return agent(status.signed_out);
    default: return agent(status.unknown);
  }
}

/** The model control while there is no model to pick: still loading, or none added. */
export function ComposerModelStatusButton(props: {
  state: ComposerModelState;
  model?: AppModelSummary;
}) {
  useAppLocale();
  if (props.model || props.state === "unavailable") {
    const label = props.model ? modelDisplayName(props.model) : appCopy.composer.modelNone;
    const hint = props.model ? unavailableHint(props.model) : appCopy.composer.modelNoneHint;
    return (
      <Tooltip label={hint}>
        <ComposerControlButton
          aria-disabled="true"
          aria-label={`${label}. ${hint}`}
          data-test-class="model-button"
        >
          <span data-test-class="composer-model-name">{label}</span>
        </ComposerControlButton>
      </Tooltip>
    );
  }
  return (
    <ComposerControlButton disabled data-test-class="model-button">
      <span data-test-class="composer-model-name">{appCopy.composer.modelLoading}</span>
    </ComposerControlButton>
  );
}
