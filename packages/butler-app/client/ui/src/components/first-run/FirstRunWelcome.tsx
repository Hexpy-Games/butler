import { useEffect, type KeyboardEvent } from "react";
import {
  Field,
  FieldLabel,
  Inline,
  InlineReference,
  Input,
  NativeSelect,
  NativeSelectOption,
  SetupStageLine,
  SetupStageStep,
  SetupWizardStepAction,
  Stack,
  Tooltip,
  Typo,
} from "@/butler-ds";
import { SUPPORTED_UI_LANGUAGES, type FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { FirstRunPrepStatus, PreparationLine } from "./FirstRunPrepStatus";
import type { FirstRunFlow } from "./useFirstRunFlow";
import { BUTLER_SITE_ICON } from "@/app/butlerSite";

/** Opens the Butler user manual's first-run page in the system browser. */
export const FIRST_RUN_GUIDE_URL = "https://butler-agent.com/help/getting-started/first-run/";

/**
 * Welcome: the greeting, the two name fields and the interface language. Run setup again, consent renewal and the
 * screen after declining ask for no name.
 */
export function FirstRunWelcome({ flow }: { flow: FirstRunFlow }) {
  const { copy, readiness, plainWelcome } = flow;
  useEffect(() => {
    if (flow.focusStart) document.getElementById("first-run-start")?.focus({ preventScroll: true });
  }, [flow.focusStart]);
  const blocked = readiness.status === "failed";
  const nameless = !plainWelcome && !flow.names.name.trim();
  const start = (
    <SetupWizardStepAction forward disabled={blocked || nameless || flow.savingConsent} id="first-run-start"
      title={blocked ? copy.agreeBlocked : undefined} onClick={flow.start}>{copy.start}</SetupWizardStepAction>
  );
  return (
    <SetupStageStep size="greeting" titleId="first-run-step-title"
      title={plainWelcome ? copy.welcomeTitle : copy.greeting}
      description={plainWelcome ? copy.welcomeLede : copy.greetingBody}
      footerStart={<WelcomeFooter flow={flow} />}
      actions={plainWelcome ? <>
        {flow.mode === "rerun" ? <SetupWizardStepAction variant="ghost" onClick={flow.cancel}>{copy.cancel}</SetupWizardStepAction> : null}
        {start}
      </> : undefined}
    >
      {plainWelcome ? null : (
        <NameFields flow={flow} onEnter={() => { if (!nameless && !blocked) flow.start(); }}>
          <Tooltip label={nameless ? copy.nameFirst : ""}>{start}</Tooltip>
        </NameFields>
      )}
    </SetupStageStep>
  );
}

function WelcomeFooter({ flow }: { flow: FirstRunFlow }) {
  const { copy } = flow;
  const failed = flow.readiness.status === "failed";
  // One tree for both states, so the selector keeps its focus and an open list when preparation fails.
  return (
    <Stack gap="sm">
      {failed ? <FirstRunPrepStatus flow={flow} /> : null}
      <Inline gap="md" cross="center" wrap>
        <NativeSelect aria-label={copy.interfaceLanguage} id="first-run-language" size="sm" value={flow.language}
          onChange={(event) => flow.setLanguage(event.target.value as FirstRunLanguage)}>
          {SUPPORTED_UI_LANGUAGES.map(({ value, label }) => <NativeSelectOption key={value} value={value}>{label}</NativeSelectOption>)}
        </NativeSelect>
        {failed ? null : <PreparationLine flow={flow} />}
        {failed ? null : <Typo.Caption as="span"><InlineReference kind="external" href={FIRST_RUN_GUIDE_URL} iconSrc={BUTLER_SITE_ICON}>{copy.learnMore}</InlineReference></Typo.Caption>}
      </Inline>
    </Stack>
  );
}

function NameFields({ flow, onEnter, children }: { flow: FirstRunFlow; onEnter: () => void; children: React.ReactNode }) {
  const { copy, names } = flow;
  const enter = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter" && !event.nativeEvent.isComposing) onEnter();
  };
  return (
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
      {children}
    </SetupStageLine>
  );
}
