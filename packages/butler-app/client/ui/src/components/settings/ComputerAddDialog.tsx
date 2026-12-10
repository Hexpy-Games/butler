import { useEffect, useId, useState } from "react";
import { appCopy } from "@/app/copy.ts";
import type { SavedCredentialView } from "@/app/types";
import {
  Button, ButtonContainer, Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle,
  ProgressMeter, ScrollArea, SettingsField, SettingsFieldGroup, SettingsFieldScopeProvider, Stack, Textarea, Tooltip, Typo,
} from "@/butler-ds";
import { COMPUTER_FIELD_IDS, EMPTY_COMPUTER_FORM } from "./computerAddErrors";
import { ComputerConnectionFields } from "./ComputerAddFlowSteps";
import { ComputerEnvironmentFields, type ComputerEnvironmentRow } from "./ComputerEnvironmentFields";
import { ComputerModelFields } from "./ComputerModelFields";
import { ProviderMark } from "./ProviderMark";
import { SettingsSelect } from "./SettingsSelect";
import type { Computer, MainModelKind } from "./computerTypes";
import { useComputerAdd } from "./hooks/useComputerAdd";
import { defaultSource, useComputerModelChoice } from "./hooks/useComputerModelChoice";

interface ComputerAddDialogProps {
  open: boolean;
  mainModel: MainModelKind;
  savedKeys: SavedCredentialView[];
  editing: Computer | null;
  onOpenChange(open: boolean): void;
  onAdded(computer: Computer, failure?: string): void;
}

export function ComputerAddDialog({ open, onOpenChange, onAdded, mainModel, savedKeys, editing }: ComputerAddDialogProps) {
  const formId = useId();
  const copy = appCopy.computers.form;
  const model = useComputerModelChoice(defaultSource(mainModel));
  const [form, setForm] = useState(EMPTY_COMPUTER_FORM);
  const add = useComputerAdd(onAdded, () => setForm((current) => ({ ...current, password: "" })));
  const [environment, setEnvironment] = useState<ComputerEnvironmentRow[]>([]);
  const [{ defaultModel, initialDefault, lastEditing }, setEditState] = useState({ defaultModel: "", initialDefault: "", lastEditing: null as Computer | null });
  useEffect(() => {
    if (!open || !editing) return;
    const modelAtOpen = editing.default_model ?? editing.applied_model ?? "";
    setEditState({ defaultModel: modelAtOpen, initialDefault: modelAtOpen, lastEditing: editing });
    setForm({ ...EMPTY_COMPUTER_FORM,
      name: editing.name, address: editing.address, folder: editing.folder,
      auth: editing.managed_key ? "password" : "keyFile",
      port: editing.port?.toString() ?? "", keyFile: editing.key_file ?? "",
      environmentText: editing.environment_text ?? "",
    });
    setEnvironment((editing.environment ?? []).map((name) => ({ id: name, name, value: "", saved: true })));
    add.reset();
    model.reset(editing.model_source);
  }, [open, editing?.id]);
  useEffect(() => {
    if (add.error) document.getElementById(COMPUTER_FIELD_IDS[add.error.field])?.focus();
  }, [add.error]);
  const modelReady = model.ready;
  const required = !form.name.trim() || !form.address.trim() || !form.folder.trim() ||
    (form.auth === "password" && !form.password && !(open ? editing : lastEditing)?.managed_key);
  return (
    <Dialog open={open} onOpenChange={(next) => { if (!add.busy) onOpenChange(next); }}>
      <DialogContent layout="scroll-body" closeLabel={appCopy.common.close} showCloseButton={!add.busy} data-test-class="computer-add-dialog">
        <DialogHeader><DialogTitle asChild><Typo.PanelTitle>{copy.editTitle}</Typo.PanelTitle></DialogTitle></DialogHeader>
        <ScrollArea fill>
          <form id={formId} onSubmit={(event) => {
            event.preventDefault();
            if (!editing || add.busy || required || !modelReady) return;
            const modelChange = defaultModel && defaultModel !== initialDefault ? defaultModel : undefined;
            void add.submit(form, model.source, environment, editing, modelChange);
          }}>
            <SettingsFieldScopeProvider>
              <SettingsFieldGroup>
                <ComputerConnectionFields form={form} setForm={setForm} add={add} step="edit" />
                <SettingsField id={COMPUTER_FIELD_IDS.environmentText} label={copy.environmentText} controlWidth="full"
                  error={add.error?.field === "environmentText" ? add.error.message : undefined}
                  control={<Textarea id={COMPUTER_FIELD_IDS.environmentText} placeholder="KEY=VALUE" rows={3}
                    value={form.environmentText} disabled={add.busy}
                    onChange={(event) => setForm({ ...form, environmentText: event.target.value })} />}
                />
                <ComputerEnvironmentFields rows={environment} onChange={setEnvironment} disabled={add.busy}
                  error={add.error?.field === "environment" ? add.error.message : undefined} />
                <ComputerModelFields model={model} savedKeys={savedKeys} busyReason={add.progress} />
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
                <Button type="submit" form={formId} aria-busy={add.busy} disabled={add.busy || required || !modelReady}>{copy.save}</Button>
              </Tooltip>
            </ButtonContainer>
          </Stack>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
