import { useAppLocale } from "@/app/copy.ts";
import { useId, useState } from "react";
import {
  Button,
  Input,
  SettingsField,
  SettingsFieldGroup,
  Stack,
  Switch,
  Typo,
} from "@/butler-ds";
import { EMPTY_MODEL_CATALOG } from "@/app/constants.ts";
import {
  modelDisplayName,
  tokenWindowLabel,
} from "@/app/utils.ts";
import { appCopy } from "@/app/copy.ts";
import { useSettingsUIStore } from "@/stores/settingsUIStore.ts";
import { SettingsSelect } from "./SettingsFormComponents";
import { ReasoningSelect } from "./ReasoningSelect";
import { WorkerProfileTaskFields } from "./WorkerProfileTaskFields";
import { selectWorkerProfileModel } from "./workerProfileUpdates";
import { workerProfileTextPatch } from "./workerProfileTextPatch";
import type {
  AppModelSummary,
  WorkerProfile,
} from "@/app/types.ts";
import { ProviderMark } from "./ProviderMark";

const FOLLOW_BUTLER_MODEL = "default";

interface WorkerProfileEditorProps {
  profile: WorkerProfile;
  models: AppModelSummary[];
  onUpdate: (partial: Partial<WorkerProfile>) => void;
  onDelete: () => void;
}

export function WorkerProfileEditor({
  profile,
  models,
  onUpdate,
  onDelete,
}: WorkerProfileEditorProps) {
  useAppLocale();
  const nameId = useId();
  const enabledId = useId();
  const saving = useSettingsUIStore((state) => state.saving);
  const [labelDraft, setLabelDraft] = useState<string | null>(null);
  const settingsFields = appCopy.settings.fields;
  const isDefault = profile.id === "default";
  const selectedModel =
    models.find((model) => model.model_ref === profile.model) ?? models[0];
  const modelOptions = models.map((model) => ({
    value: model.model_ref,
    label: `${model.provider_label} / ${modelDisplayName(model)} (${tokenWindowLabel(model.context_window_tokens)})`,
    icon: <ProviderMark providerId={model.provider_id} platform={model.platform} />,
  }));

  function commitLabel() {
    const trimmed = (labelDraft ?? profile.label).trim();
    setLabelDraft(null);
    const patch = workerProfileTextPatch(profile, "label", trimmed);
    if (patch) onUpdate(patch);
  }

  function changeModel(value: string) {
    onUpdate(selectWorkerProfileModel(models, value, profile.reasoning_effort));
  }

  return (
    <SettingsFieldGroup data-test-class="worker-profile">
        <Typo.PanelSectionTitle as="h3">{profile.label}</Typo.PanelSectionTitle>
        <SettingsField
          id={nameId}
          settingId="worker-name"
          data-test-class="settings-field"
          label={settingsFields.name}
          control={
            <Input
              id={nameId}
              value={labelDraft ?? profile.label}
              disabled={saving}
              onChange={(event) => setLabelDraft(event.target.value)}
              onBlur={() => commitLabel()}
            />
          }
        />
        <SettingsField
          id={enabledId}
          settingId="worker-enabled"
          data-test-class="settings-field"
          label={settingsFields.enabled}
          control={
            <Switch
              id={enabledId}
              checked={profile.enabled}
              disabled={saving || isDefault}
              onCheckedChange={(value) => {
                if (!isDefault) onUpdate({ enabled: value });
              }}
            />
          }
        />
        <WorkerProfileTaskFields profile={profile} onCommit={onUpdate} />
        <SettingsSelect
          settingId="worker-model"
          label={settingsFields.model}
          disabled={saving}
          value={
            selectedModel?.model_ref ?? EMPTY_MODEL_CATALOG.default_model_ref
          }
          onChange={changeModel}
          options={modelOptions}
        />
        <ReasoningSelect
          settingId="worker-reasoning"
          label={settingsFields.reasoning}
          disabled={saving}
          model={selectedModel}
          value={profile.reasoning_effort}
          onChange={(value) => onUpdate({ reasoning_effort: value })}
        />
        <SettingsSelect
          settingId="worker-fallback-model"
          label={settingsFields.fallbackModel}
          disabled={saving}
          value={profile.fallback_model ?? FOLLOW_BUTLER_MODEL}
          onChange={(value) => onUpdate({ fallback_model: value === FOLLOW_BUTLER_MODEL ? undefined : value })}
          options={[{ value: FOLLOW_BUTLER_MODEL, label: appCopy.settings.workerProfilesPanel.sameAsButlerModel }, ...modelOptions]}
        />
        {!isDefault && (
          <Stack align="row" justify="end">
            <Button
              type="button"
              size="sm"
              variant="destructive"
              disabled={saving}
              data-test-class="worker-profile-delete"
              onClick={onDelete}
            >
              {appCopy.common.delete}
            </Button>
          </Stack>
        )}
    </SettingsFieldGroup>
  );
}
