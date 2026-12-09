import { useEffect, useId, useState, type ComponentProps, type Dispatch, type SetStateAction } from "react";
import { appCopy } from "@/app/copy.ts";
import type { SavedCredentialView } from "@/app/types";
import {
  Button, ButtonContainer, Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle,
  Input, ProgressMeter, ScrollArea, SegmentedControl, SettingsField, SettingsFieldGroup, SettingsFieldScopeProvider, Stack, Textarea, Tooltip, Typo,
} from "@/butler-ds";
import { COMPUTER_FIELD_IDS, type ComputerField, type ComputerForm } from "./computerAddErrors";
import { ComputerEnvironmentFields, type ComputerEnvironmentRow } from "./ComputerEnvironmentFields";
import { ComputerModelFields } from "./ComputerModelFields";
import { ProviderMark } from "./ProviderMark";
import { SettingsSelect } from "./SettingsSelect";
import type { Computer, MainModelKind } from "./computerTypes";
import { useComputerAdd } from "./hooks/useComputerAdd";
import { defaultSource, useComputerModelChoice } from "./hooks/useComputerModelChoice";

const EMPTY_FORM: ComputerForm = { name: "", address: "", auth: "password", password: "", port: "", keyFile: "", folder: "", environmentText: "" };
type ConnectionField = Pick<ComponentProps<typeof Input>, "placeholder" | "autoFocus" | "maxLength" | "size" | "type" | "autoComplete" | "inputMode"> & {
  field: Exclude<ComputerField, "environment" | "environmentText">;
  description?: string;
};

interface ComputerAddDialogProps {
  open: boolean;
  mainModel: MainModelKind;
  savedKeys: SavedCredentialView[];
  editing?: Computer | null;
  onOpenChange(open: boolean): void;
  onAdded(computer: Computer, failure?: string): void;
}

export function ComputerAddDialog({ open, onOpenChange, onAdded, mainModel, savedKeys, editing }: ComputerAddDialogProps) {
  const formId = useId();
  const copy = appCopy.computers.form;
  const model = useComputerModelChoice(defaultSource(mainModel));
  const [form, setForm] = useState(EMPTY_FORM);
  const add = useComputerAdd(onAdded, () => setForm((current) => ({ ...current, password: "" })));
  const [environment, setEnvironment] = useState<ComputerEnvironmentRow[]>([]);
  const [{ defaultModel, initialDefault, lastEditing }, setEditState] = useState({ defaultModel: "", initialDefault: "", lastEditing: null as Computer | null });
  useEffect(() => {
    if (!open) return;
    const modelAtOpen = editing?.default_model ?? editing?.applied_model ?? "";
    setEditState({ defaultModel: modelAtOpen, initialDefault: modelAtOpen, lastEditing: editing ?? null });
    setForm(editing ? { ...EMPTY_FORM,
      name: editing.name, address: editing.address, folder: editing.folder,
      auth: editing.managed_key ? "password" : "keyFile",
      port: editing.port?.toString() ?? "", keyFile: editing.key_file ?? "",
      environmentText: editing.environment_text ?? "",
    } : EMPTY_FORM);
    setEnvironment((editing?.environment ?? []).map((name) => ({ id: name, name, value: "", saved: true })));
    add.reset();
    model.reset(editing?.model_source ?? defaultSource(mainModel));
  }, [open, editing?.id]);
  useEffect(() => {
    if (add.error) document.getElementById(COMPUTER_FIELD_IDS[add.error.field])?.focus();
  }, [add.error]);
  const isEditing = Boolean(open ? editing : lastEditing);
  const modelReady = !isEditing || model.ready;
  const required = !form.name.trim() || !form.address.trim() || !form.folder.trim() ||
    (form.auth === "password" && !form.password && !(open ? editing : lastEditing)?.managed_key);
  return (
    <Dialog open={open} onOpenChange={(next) => { if (!add.busy) onOpenChange(next); }}>
      <DialogContent layout="scroll-body" closeLabel={appCopy.common.close} showCloseButton={!add.busy} data-test-class="computer-add-dialog">
        <DialogHeader><DialogTitle asChild><Typo.PanelTitle>{isEditing ? copy.editTitle : copy.title}</Typo.PanelTitle></DialogTitle></DialogHeader>
        <ScrollArea fill>
          <form id={formId} onSubmit={(event) => {
            event.preventDefault();
            if (add.busy || required || !modelReady) return;
            const modelSource = editing ? model.source : defaultSource(mainModel);
            const modelChange = defaultModel && defaultModel !== initialDefault ? defaultModel : undefined;
            void add.submit(editing ? form : { ...form, environmentText: "" }, modelSource, editing ? environment : [], editing ?? undefined, modelChange);
          }}>
            <SettingsFieldScopeProvider>
              <SettingsFieldGroup>
                <ComputerConnectionFields form={form} setForm={setForm} add={add} isEditing={isEditing} />
                {isEditing && <>
                  <SettingsField id={COMPUTER_FIELD_IDS.environmentText} label={copy.environmentText} controlWidth="full"
                    error={add.error?.field === "environmentText" ? add.error.message : undefined}
                    control={<Textarea id={COMPUTER_FIELD_IDS.environmentText} placeholder="KEY=VALUE" rows={3}
                      value={form.environmentText} disabled={add.busy}
                      onChange={(event) => setForm({ ...form, environmentText: event.target.value })} />}
                  />
                  <ComputerEnvironmentFields rows={environment} onChange={setEnvironment} disabled={add.busy}
                    error={add.error?.field === "environment" ? add.error.message : undefined} />
                  <ComputerModelFields model={model} savedKeys={savedKeys} busyReason={add.progress} />
                </>}
                {!!editing?.models?.length && <SettingsSelect label={appCopy.computers.setup.modelField} controlWidth="full"
                  options={editing.models.map(({ model_ref, display_name }) => ({
                    value: model_ref, label: display_name, icon: <ProviderMark providerId={model_ref.split("/")[0]} besideProviderName />,
                  }))} value={defaultModel} onChange={(value) => setEditState({ defaultModel: value, initialDefault, lastEditing })} placeholder={appCopy.computers.setup.none} disabledReason={add.progress} />}
              </SettingsFieldGroup>
            </SettingsFieldScopeProvider>
          </form>
        </ScrollArea>
        <DialogFooter>
          <Stack align="row" cross="center" gap="md" grow justify="end">
            {add.busy && <Stack grow minWidth="0"><ProgressMeter indeterminate label={add.progress} /></Stack>}
            <ButtonContainer size="default" justify="end">
              <Tooltip label={add.progress}>
                <Button type="button" variant="outline" disabled={add.busy} onClick={() => onOpenChange(false)}>{appCopy.common.cancel}</Button>
              </Tooltip>
              <Tooltip label={add.progress ?? (required ? copy.required : !modelReady ? appCopy.computers.model.chooseKeyFirst : undefined)}>
                <Button type="submit" form={formId} aria-busy={add.busy} disabled={add.busy || required || !modelReady}>{isEditing ? copy.save : copy.submit}</Button>
              </Tooltip>
            </ButtonContainer>
          </Stack>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function ComputerConnectionFields({ form, setForm, add, isEditing }: {
  form: ComputerForm;
  setForm: Dispatch<SetStateAction<ComputerForm>>;
  add: ReturnType<typeof useComputerAdd>;
  isEditing: boolean;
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
  const address = renderField({ field: "address", placeholder: copy.addressPlaceholderAlias, description: isEditing ? copy.addressHint : undefined });
  const port = renderField({ field: "port", placeholder: copy.portPlaceholder, inputMode: "numeric", size: isEditing ? undefined : 6 });
  const options = [
    { value: "password", label: copy.authPassword },
    { value: "keyFile", label: copy.authKeyFile },
  ].map((option) => ({ ...option, disabled: add.busy, disabledReason: add.progress }));
  return (
    <>
      {renderField({ field: "name", placeholder: copy.namePlaceholder, autoFocus: true, maxLength: 80 })}
      {isEditing ? <>{address}{port}</> : (
        <Stack align="row" gap="md" wrap>
          <Stack grow minWidth="0" basis="sm">{address}</Stack>
          <Stack basis="content" maxWidth="full">{port}</Stack>
        </Stack>
      )}
      <SettingsField label={copy.auth} controlWidth="full"
        control={<SegmentedControl ariaLabel={copy.auth} options={options} value={form.auth}
          onValueChange={(auth) => setForm({ ...form, auth: auth === "keyFile" ? "keyFile" : "password", password: "" })} />}
      />
      {renderField(form.auth === "password"
        ? { field: "password", description: copy.passwordHint, type: "password", autoComplete: "off" }
        : { field: "keyFile", placeholder: copy.keyFilePlaceholder })}
      {renderField({ field: "folder", placeholder: copy.folderPlaceholder, description: isEditing ? copy.folderHint : undefined })}
    </>
  );
}
