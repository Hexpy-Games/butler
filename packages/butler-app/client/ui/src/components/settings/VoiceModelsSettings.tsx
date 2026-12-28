import { useEffect, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { notifyError } from "@/app/notifications";
import { Button, Settings, SettingsFieldGroup, SettingsSection } from "@/butler-ds";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { type VoiceSelection, voiceMegabytes, voiceModelName, voiceSettings } from "../voice/voiceApi";
import { refreshVoiceSettings, useVoiceDownloadPolling, useVoiceStore } from "../voice/voiceStore";
import { ProviderMark } from "./ProviderMark";
import { SettingsSelect } from "./SettingsSelect";

export function VoiceModelsSettings() {
  useAppLocale();
  const settings = useVoiceStore(s => s.settings);
  const openManagement = useSettingsUIStore(s => s.openVoiceModelManagement);
  const [busy, setBusy] = useState(false);
  const copy = appCopy.conversation.voice;
  useEffect(() => { void refreshVoiceSettings().catch(error => notifyError(error, appCopy.settings.errors.saveFailed)); }, []);
  useVoiceDownloadPolling(true);
  const local = settings?.models.filter(model => model.bytes !== null) ?? [];
  const smallest = Math.min(...local.map(model => model.bytes!));
  const selected = settings?.models.find(model => model.model_ref === settings.selected);
  const options = (settings?.models ?? []).filter(model => model.state !== null || settings?.registered.includes(model.model_ref)).map(model => ({
    value: model.model_ref,
    label: model.display_name,
    group: model.state !== null ? copy.local : model.provider_id === "custom-voice" ? appCopy.conversation.imageTools.custom : model.provider_label,
    icon: <ProviderMark providerId={model.provider_id} />,
    description: model.bytes === null ? undefined : copy.size(voiceMegabytes(model.bytes)) +
      (model.recommended ? ` · ${copy.recommended}` : model.bytes === smallest ? ` · ${copy.light}` : ""),
  }));

  async function save(selection: VoiceSelection) {
    setBusy(true);
    try {
      useVoiceStore.setState({ settings: await voiceSettings(selection) });
    } catch (error) { notifyError(error, appCopy.settings.errors.saveFailed); }
    finally { setBusy(false); }
  }

  return <SettingsSection id="voice" kind="form" title={copy.title}>
    <SettingsFieldGroup>
      <SettingsSelect label={copy.input} settingId="voice" controlWidth="full" value={selected?.model_ref ?? "off"}
        disabled={busy || !settings} options={[{ value: "off", label: copy.off }, ...options]}
        onChange={ref => void save(ref === "off" ? { enabled: false } : { model_ref: ref })}
        description={selected && (selected.state === null ? copy.remoteDescription(voiceModelName(selected)) : copy.localDescription)}
        action={<Button type="button" size="lg" variant="outline" disabled={!settings} onClick={openManagement}>
          <Settings size="md" /> {appCopy.settings.modelManagement.manageButton}
        </Button>} />
    </SettingsFieldGroup>
  </SettingsSection>;
}
