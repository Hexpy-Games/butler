import type { KeyboardEvent } from "react";
import { Field, FieldLabel, Input, SetupStageLine, SetupWizardStepAction, Tooltip } from "@/butler-ds";
import { FirstRunStepCard } from "./FirstRunStepCard";
import type { FirstRunFlow } from "./useFirstRunFlow";

/** The user's name and form of address, saved on Next. Only a first run asks. */
export function FirstRunNames({ flow }: { flow: FirstRunFlow }) {
  const { copy, names } = flow;
  const nameless = !names.name.trim();
  const enter = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter" && !event.nativeEvent.isComposing) names.save();
  };
  return (
    <FirstRunStepCard flow={flow} title={copy.nameTitle} description={copy.nameBody} titleId="first-run-step-title"
      onBack={flow.backFromName}
      actions={<Tooltip label={nameless ? copy.nameFirst : ""}>
        <SetupWizardStepAction forward disabled={nameless || names.saving} id="first-run-name-next" onClick={names.save}>{copy.next}</SetupWizardStepAction>
      </Tooltip>}>
      <SetupStageLine>
        <Field>
          <FieldLabel htmlFor="first-run-name">{copy.nameLabel}</FieldLabel>
          <Input id="first-run-name" required maxLength={40} value={names.name} placeholder={copy.namePlaceholder} autoComplete="off"
            onChange={(event) => names.setName(event.target.value)} onKeyDown={enter} />
        </Field>
        <Field>
          <FieldLabel htmlFor="first-run-address">{copy.addressLabel}</FieldLabel>
          <Input id="first-run-address" maxLength={40} value={names.called} placeholder={names.fallback || copy.addressPlaceholder}
            autoComplete="off" onChange={(event) => names.setCalled(event.target.value)} onKeyDown={enter} />
        </Field>
      </SetupStageLine>
    </FirstRunStepCard>
  );
}
