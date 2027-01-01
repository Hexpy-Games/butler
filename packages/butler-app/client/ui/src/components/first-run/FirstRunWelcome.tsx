import { useEffect } from "react";
import {
  Field,
  FieldLabel,
  Inline,
  InlineReference,
  NativeSelect,
  NativeSelectOption,
  SetupStageSheet,
  SetupStageStep,
  SetupWizardStepAction,
  Typo,
} from "@/butler-ds";
import { SUPPORTED_UI_LANGUAGES, type FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { FirstRunPrepStatus, PreparationLine } from "./FirstRunPrepStatus";
import type { FirstRunFlow } from "./useFirstRunFlow";
import { BUTLER_SITE_ICON } from "@/app/butlerSite";

/** Opens the Butler user manual's first-run page in the system browser. */
export const FIRST_RUN_GUIDE_URL = "https://butler-agent.com/help/getting-started/first-run/";

/** Welcome: what Butler does and the interface language. The same screen in every mode. */
export function FirstRunWelcome({ flow }: { flow: FirstRunFlow }) {
  const { copy, readiness } = flow;
  useEffect(() => {
    if (flow.focusStart) document.getElementById("first-run-start")?.focus({ preventScroll: true });
  }, [flow.focusStart]);
  const blocked = readiness.status === "failed";
  return (
    <SetupStageStep size="greeting" titleId="first-run-step-title" title={copy.welcomeTitle} description={copy.welcomeLede}
      footerStart={<WelcomeFooter flow={flow} />}
      actions={<>
        {flow.mode === "rerun" ? <SetupWizardStepAction variant="ghost" onClick={flow.cancel}>{copy.cancel}</SetupWizardStepAction> : null}
        <SetupWizardStepAction forward disabled={blocked || flow.savingConsent} id="first-run-start"
          title={blocked ? copy.agreeBlocked : undefined} onClick={flow.start}>{copy.start}</SetupWizardStepAction>
      </>}
    >
      <SetupStageSheet size="field">
        <Field>
          <FieldLabel htmlFor="first-run-language">{copy.interfaceLanguage}</FieldLabel>
          <NativeSelect id="first-run-language" stretch value={flow.language}
            onChange={(event) => flow.setLanguage(event.target.value as FirstRunLanguage)}>
            {SUPPORTED_UI_LANGUAGES.map(({ value, label }) => <NativeSelectOption key={value} value={value}>{label}</NativeSelectOption>)}
          </NativeSelect>
        </Field>
      </SetupStageSheet>
    </SetupStageStep>
  );
}

function WelcomeFooter({ flow }: { flow: FirstRunFlow }) {
  const { copy } = flow;
  if (flow.readiness.status === "failed") return <FirstRunPrepStatus flow={flow} />;
  return (
    <Inline gap="md" cross="center" wrap>
      <PreparationLine flow={flow} />
      <Typo.Caption as="span"><InlineReference kind="external" href={FIRST_RUN_GUIDE_URL} iconSrc={BUTLER_SITE_ICON}>{copy.learnMore}</InlineReference></Typo.Caption>
    </Inline>
  );
}
