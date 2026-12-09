import { useEffect, useId, useMemo, useState, type ReactNode } from "react";
import { appCopy } from "@/app/copy.ts";
import { notifyStatus } from "@/app/notifications.ts";
import {
  Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle, Presence,
  SettingsFieldGroup, SettingsFieldScopeProvider, SetupWizardProgress, SetupWizardStepAction, Stack, Tooltip, Typo,
} from "@/butler-ds";
import { ChatGptSignInCard } from "@/components/chatgpt/ChatGptSignInCard";
import { useSignIn } from "@/components/first-run/useSignIn";
import { COMPUTER_FIELD_IDS, EMPTY_COMPUTER_FORM } from "./computerAddErrors";
import { ComputerAddProgress, ComputerConnectionFields, FlowActions, ModelStep } from "./ComputerAddFlowSteps";
import { computerSignInTransport, listComputers, type Computer } from "./computersApi";
import type { MainModelKind } from "./computerTypes";
import { useComputerAdd } from "./hooks/useComputerAdd";
import { defaultSource } from "./hooks/useComputerModelChoice";

type Step = keyof typeof appCopy.computers.flow.stepLabels;

export function ComputerAddFlow({ computer, mainModel, onClose }: {
  computer: Computer | null;
  mainModel: MainModelKind;
  onClose(): void;
}) {
  const copy = appCopy.computers;
  const [step, setStep] = useState<Step>(computer
    ? computer.model_state === "chatgpt_sign_in" ? "chatgpt" : "model"
    : "connect");
  const [current, setCurrent] = useState(computer);
  const [includesChatGpt, setIncludesChatGpt] = useState(step === "chatgpt");
  const [form, setForm] = useState(EMPTY_COMPUTER_FORM);
  const add = useComputerAdd((started, failure) => {
    if (failure) {
      notifyStatus(failure, { id: "computers", tone: "error" });
      onClose();
      return;
    }
    const needsChatGpt = started.model_state === "chatgpt_sign_in";
    setIncludesChatGpt(needsChatGpt);
    setCurrent(started);
    setStep(needsChatGpt ? "chatgpt" : "model");
  }, () => setForm((previous) => ({ ...previous, password: "" })));
  const active = add.busy ? "progress" : step;
  const transport = useMemo(() => computerSignInTransport(current?.id ?? ""), [current?.id]);
  const signIn = useSignIn({ transport, onSignedIn: async () => {
    const result = await listComputers().catch(() => undefined);
    setCurrent(result?.computers.find(({ id }) => id === current?.id) ?? current);
    setStep("model");
  } });
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (add.error && (active === "connect" || active === "folder")) {
      document.getElementById(COMPUTER_FIELD_IDS[add.error.field])?.focus();
    }
  }, [add.error, active]);

  function close() {
    signIn.leave();
    onClose();
  }

  const steps: Step[] = computer ? [] : ["connect", "folder", "progress"];
  if (includesChatGpt) steps.push("chatgpt");
  steps.push("model");

  return (
    <ComputerAddFlowDialog step={active} steps={steps} computer={current} busy={add.busy || saving} onClose={close}>
      {active === "progress" ? <ComputerAddProgress progress={add.progress} auth={form.auth} /> :
        active === "connect" || active === "folder" ? (
          <ConnectionStep step={active} form={form} setForm={setForm} add={add} close={close}
            onStep={setStep} onAdd={async () => {
              const error = await add.submit(form, defaultSource(mainModel), []);
              if (error !== undefined) setStep(error?.field === "folder" ? "folder" : "connect");
            }} />
        ) : active === "chatgpt" ? (
          <>
            {signIn.phase !== "idle" && <ChatGptSignInCard signIn={signIn} account={null} />}
            <FlowActions>
              {signIn.phase === "starting" || signIn.phase === "waiting"
                ? <SetupWizardStepAction onClick={() => void signIn.cancel()}>{appCopy.common.cancel}</SetupWizardStepAction>
                : <>
                  <SetupWizardStepAction onClick={() => setStep("model")}>{copy.setup.skip}</SetupWizardStepAction>
                  <SetupWizardStepAction forward onClick={() => void signIn.start()}>{copy.setup.signIn}</SetupWizardStepAction>
                </>}
            </FlowActions>
          </>
        ) : current && <ModelStep computer={current} saving={saving} setSaving={setSaving} close={close} />}
    </ComputerAddFlowDialog>
  );
}

function ComputerAddFlowDialog({ step, steps, computer, busy, onClose, children }: {
  step: Step; steps: Step[]; computer: Computer | null; busy: boolean; onClose(): void; children: ReactNode;
}) {
  const { flow, form, setup } = appCopy.computers;
  const title = { connect: flow.connectTitle, folder: flow.folderTitle, progress: flow.progressTitle, chatgpt: setup.chatgptTitle, model: setup.modelTitle }[step];
  const description = step === "connect" ? flow.connectDescription : step === "folder" ? form.folderHint
    : step === "chatgpt" ? setup.chatgptDescription(computer?.name ?? "") : undefined;
  const descriptionId = useId();
  return (
    <Dialog open onOpenChange={(open) => { if (!open && !busy) onClose(); }}>
      <DialogContent size="md" closeLabel={appCopy.common.close} showCloseButton={!busy}
        aria-describedby={description ? descriptionId : undefined} data-test-class="computer-add-flow">
        <DialogHeader>
          <Stack align="row" cross="start" justify="end" gap="md">
            <SetupWizardProgress steps={steps.map((id) => ({ id, label: flow.stepLabels[id] }))}
              activeIndex={steps.indexOf(step)} ariaLabel={flow.steps} />
          </Stack>
        </DialogHeader>
        <Stack gap="xs" minWidth="0">
          <DialogTitle asChild><Typo.H4>{title}</Typo.H4></DialogTitle>
          {description && <DialogDescription id={descriptionId} asChild><Typo.Body tone="secondary">{description}</Typo.Body></DialogDescription>}
        </Stack>
        <Presence present motion="rise" key={step}>
          <Stack gap="lg">{children}</Stack>
        </Presence>
      </DialogContent>
    </Dialog>
  );
}

function ConnectionStep({ step, form, setForm, add, close, onStep, onAdd }: {
  step: "connect" | "folder"; form: typeof EMPTY_COMPUTER_FORM;
  setForm: Parameters<typeof ComputerConnectionFields>[0]["setForm"];
  add: ReturnType<typeof useComputerAdd>; close(): void; onStep(step: Step): void; onAdd(): Promise<void>;
}) {
  const copy = appCopy.computers;
  const connect = step === "connect";
  const required = connect
    ? !form.name.trim() || !form.address.trim() || (form.auth === "password" && !form.password)
    : !form.folder.trim();
  const formId = useId();
  return (
    <>
      <form id={formId} onSubmit={(event) => {
        event.preventDefault();
        if (required || add.busy) return;
        if (connect) onStep("folder");
        else void onAdd();
      }}>
        <SettingsFieldScopeProvider>
          <SettingsFieldGroup><ComputerConnectionFields {...{ form, setForm, add, step }} /></SettingsFieldGroup>
        </SettingsFieldScopeProvider>
      </form>
      <FlowActions>
        <SetupWizardStepAction onClick={connect ? close : () => onStep("connect")}>
          {connect ? appCopy.common.cancel : copy.flow.back}
        </SetupWizardStepAction>
        <Tooltip label={required ? copy.form.required : undefined}>
          <SetupWizardStepAction forward type="submit" form={formId} disabled={required}>
            {connect ? copy.flow.next : copy.form.submit}
          </SetupWizardStepAction>
        </Tooltip>
      </FlowActions>
    </>
  );
}
