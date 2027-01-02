import { useLayoutEffect, useRef, type ReactNode } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import {
  AlertCircle, Button, ButtonContainer, DialogDescription, DialogFooter, DialogHeader, DialogTitle,
  Notice, Presence, ScrollArea, SetupWizardProgress, SetupWizardStepAction, Space, Spinner, Stack, Tooltip, Typo,
} from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { wizardSteps } from "../wizardSteps";

export const WIZARD_DESCRIPTION_ID = "import-wizard-description";

export function WizardFrame({ title, description, children, start, actions }: {
  title: string; description?: string; children?: ReactNode; start?: ReactNode; actions?: ReactNode;
}) {
  const titleRef = useRef<HTMLHeadingElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const state = useImportWizardStore();
  const memoryEnabled = useSettingsUIStore(settings => Boolean(settings.personalization?.profiling.enabled));
  useAppLocale();
  const text = appCopy.settings.agentImport.wizard;
  const { view, itemsKey } = state;
  const steps = state.run?.steps ?? wizardSteps(state, memoryEnabled);
  const pages = steps.filter(step => step.view === "items");
  const progress = [...new Set(steps.map(step => step.view))];
  const page = pages.findIndex(step => step.itemsKey === itemsKey);
  useLayoutEffect(() => {
    scrollRef.current?.scrollTo(0, 0);
    titleRef.current?.focus({ preventScroll: true });
  }, [view, itemsKey]);
  return <>
    <DialogHeader>
      <Stack gap="md" minWidth="0">
        {view !== "undo" && view !== "undone" && <SetupWizardProgress ariaLabel={text.stepsLabel}
          activeIndex={progress.findIndex(step => step === view)}
          steps={progress.map(step => ({
            id: step, label: step === "items" && view === "items" && pages.length > 1
              ? <>{text.steps.items} <Typo.Caption as="span" tone="tertiary" numeric="tabular">{page + 1}/{pages.length}</Typo.Caption></>
              : text.steps[step],
          }))} />}
        <Stack gap="xs" minWidth="0">
          <DialogTitle asChild><Typo.H4 ref={titleRef} tabIndex={-1}>{title}</Typo.H4></DialogTitle>
          <DialogDescription id={WIZARD_DESCRIPTION_ID} hidden={!description} asChild>
            <Typo.Body tone="secondary">{description}</Typo.Body>
          </DialogDescription>
        </Stack>
      </Stack>
    </DialogHeader>
    <ScrollArea fill scrollRef={scrollRef}><Space size="sm" />
      <Presence present motion="rise" key={itemsKey ?? view}><Stack gap="lg">{children}</Stack></Presence>
      <Space size="sm" />
    </ScrollArea>
    {(start || actions) && <DialogFooter>
      <Stack align="row" gap="sm" grow wrap justify={start ? "between" : "end"}>
        {start && <ButtonContainer size="lg">{start}</ButtonContainer>}
        <ButtonContainer size="lg" justify="end" grow>{actions}</ButtonContainer>
      </Stack>
    </DialogFooter>}
  </>;
}

export function StepActions({ label, disabledReason, first = false, onNext, children }: {
  label?: string; disabledReason?: string; first?: boolean; onNext?: () => void; children?: ReactNode;
}) {
  const text = appCopy.settings.agentImport.wizard;
  const move = useImportWizardStore(state => state.move);
  return <>
    {!first && <SetupWizardStepAction onClick={() => move(-1)}>{text.back}</SetupWizardStepAction>}
    {children}
    <Tooltip label={disabledReason}><SetupWizardStepAction forward disabled={Boolean(disabledReason)}
      onClick={onNext ?? (() => move(1))}>{label ?? text.next}</SetupWizardStepAction></Tooltip>
  </>;
}

export function WizardError({ message, retry }: { message: string; retry(): void }) {
  return <Stack role="alert"><Notice tone="error" icon={<AlertCircle size="md" />} message={message}
    action={<Button size="sm" variant="outline" onClick={retry}>{appCopy.settings.agentImport.wizard.retry}</Button>} /></Stack>;
}

export function WizardLoading({ label }: { label?: string }) {
  return <Stack align="row" gap="sm" cross="center" role="status">
    <Spinner size={16} />{label && <Typo.Body tone="secondary">{label}</Typo.Body>}
  </Stack>;
}

export function FinishActions() {
  const { more, sessions } = appCopy.settings.agentImport;
  const finish = useImportWizardStore(state => state.finish);
  return <><SetupWizardStepAction onClick={() => finish(false)}>{more}</SetupWizardStepAction>
    <Button size="lg" onClick={() => finish(true)}>{sessions.done}</Button></>;
}
