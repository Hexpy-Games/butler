import { useState, type ComponentProps, type Dispatch, type ReactNode, type SetStateAction } from "react";
import { appCopy } from "@/app/copy.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
import {
  ButtonContainer, CheckCircle2, Circle, DialogFooter, IconSlot, Input, SegmentedControl, SettingsField,
  SettingsFieldGroup, SettingsFieldScopeProvider, SetupWizardStepAction, Spinner, Stack, Tooltip, Typo,
} from "@/butler-ds";
import { setComputerDefaultModel, type Computer } from "./computersApi";
import { ProviderMark } from "./ProviderMark";
import { SettingsSelect } from "./SettingsSelect";
import { COMPUTER_FIELD_IDS, type ComputerField, type ComputerForm } from "./computerAddErrors";
import type { useComputerAdd } from "./hooks/useComputerAdd";

type ConnectionField = Pick<ComponentProps<typeof Input>, "placeholder" | "autoFocus" | "maxLength" | "size" | "type" | "autoComplete" | "inputMode"> & {
  field: Exclude<ComputerField, "environment" | "environmentText">;
  description?: string;
};

export function ComputerConnectionFields({ form, setForm, add, step }: {
  form: ComputerForm;
  setForm: Dispatch<SetStateAction<ComputerForm>>;
  add: ReturnType<typeof useComputerAdd>;
  step: "connect" | "folder" | "edit";
}) {
  const copy = appCopy.computers.form;
  function renderField({ field, description, ...props }: ConnectionField) {
    const id = COMPUTER_FIELD_IDS[field];
    return (
      <SettingsField key={field} id={id} label={copy[field]} description={description} controlWidth="full"
        error={add.error?.field === field ? add.error.message : undefined}
        control={<Input {...props} id={id} value={form[field]} disabled={add.busy}
          onChange={(event) => setForm({ ...form, [field]: event.target.value })} />}
      />
    );
  }
  const folder = { field: "folder", placeholder: copy.folderPlaceholder, description: step === "edit" ? copy.folderHint : undefined } as const;
  if (step === "folder") return renderField({ ...folder, autoFocus: true });
  const options = [
    { value: "password", label: copy.authPassword },
    { value: "keyFile", label: copy.authKeyFile },
  ].map((option) => ({ ...option, disabled: add.busy, disabledReason: add.progress }));
  return (
    <>
      {renderField({ field: "name", placeholder: copy.namePlaceholder, autoFocus: true, maxLength: 80 })}
      {renderField({ field: "address", placeholder: copy.addressPlaceholderAlias, description: step === "edit" ? copy.addressHint : undefined })}
      {step === "edit" && renderField({ field: "port", placeholder: copy.portPlaceholder, inputMode: "numeric" })}
      <SettingsField label={copy.auth} controlWidth="full"
        control={<SegmentedControl ariaLabel={copy.auth} options={options} value={form.auth}
          onValueChange={(auth) => setForm({ ...form, auth: auth === "keyFile" ? "keyFile" : "password", password: "" })} />}
      />
      {renderField(form.auth === "password"
        ? { field: "password", description: copy.passwordHint, type: "password", autoComplete: "off" }
        : { field: "keyFile", placeholder: copy.keyFilePlaceholder })}
      {step === "edit" && renderField(folder)}
    </>
  );
}

export function ComputerAddProgress({ progressStep, auth }: {
  progressStep: ReturnType<typeof useComputerAdd>["progressStep"];
  auth: ComputerForm["auth"];
}) {
  const copy = appCopy.computers.form;
  const rows = [
    { id: "checking", label: copy.progress.checking },
    { id: "adding", label: auth === "password" ? copy.installingKey : copy.progress.registering },
    { id: "starting", label: copy.progress.starting },
  ];
  const current = Math.max(0, rows.findIndex(({ id }) => id === progressStep));
  return (
    <Stack gap="sm" role="list">
      {rows.map(({ id, label }, index) => (
        <Stack key={id} align="row" cross="start" gap="md" role="listitem" aria-current={index === current ? "step" : undefined}>
          <IconSlot size="md" minHeight="line" tone={index > current ? "tertiary" : undefined} aria-hidden="true">
            {index < current ? <CheckCircle2 size="md" /> : index === current ? <Spinner size={16} /> : <Circle size="sm" />}
          </IconSlot>
          <Typo.Body tone={index > current ? "secondary" : undefined}>{label}</Typo.Body>
        </Stack>
      ))}
    </Stack>
  );
}

export function FlowActions({ children }: { children: ReactNode }) {
  return <DialogFooter><ButtonContainer size="lg" justify="end">{children}</ButtonContainer></DialogFooter>;
}

export function ModelStep({ computer, saving, setSaving, close }: {
  computer: Computer; saving: boolean; setSaving(saving: boolean): void; close(): void;
}) {
  const copy = appCopy.computers.setup;
  const models = computer.models ?? [];
  const [selected, setSelected] = useState<string>();
  const value = selected ?? models.find(({ model_ref }) => model_ref === computer.applied_model)?.model_ref ?? models[0]?.model_ref ?? "";
  async function save() {
    if (!value || saving) return;
    setSaving(true);
    try {
      await setComputerDefaultModel(computer.id, value);
      notifyStatus(copy.saved, { id: "computers", tone: "ok" });
      close();
    } catch (error) {
      notifyError(error, copy.saveFailed, { id: "computers" });
      setSaving(false);
    }
  }
  return (
    <>
      <SettingsFieldScopeProvider>
        <SettingsFieldGroup>
          <SettingsSelect label={copy.modelField} controlWidth="full" value={value} onChange={setSelected}
            placeholder={models.length ? undefined : copy.noModels} disabledReason={models.length ? undefined : copy.noModels}
            options={models.map(({ model_ref, display_name }) => ({
              value: model_ref, label: display_name, icon: <ProviderMark providerId={model_ref.split("/")[0]} besideProviderName />,
            }))} />
        </SettingsFieldGroup>
      </SettingsFieldScopeProvider>
      <FlowActions>
        <SetupWizardStepAction disabled={saving} onClick={close}>{copy.none}</SetupWizardStepAction>
        <Tooltip label={saving ? appCopy.settings.security.working : !value ? copy.noModels : undefined}>
          <SetupWizardStepAction forward disabled={!value || saving} onClick={() => void save()}>{copy.save}</SetupWizardStepAction>
        </Tooltip>
      </FlowActions>
    </>
  );
}
