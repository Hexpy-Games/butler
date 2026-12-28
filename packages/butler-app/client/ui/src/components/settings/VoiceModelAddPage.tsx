import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { SettingsSection } from "@/butler-ds";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { registerVoiceModel, type VoiceSettings } from "../voice/voiceApi";
import { useVoiceDownloadPolling, useVoiceStore } from "../voice/voiceStore";
import { CustomVoiceModelForm } from "./CustomVoiceModelForm";
import { HostedMediaModelForm } from "./ImageModelAddPage";
import { ModelRouteFrame } from "./ModelRouteFrame";
import { ProviderMark } from "./ProviderMark";
import { SettingsPage, SettingsSelect } from "./SettingsFormComponents";
import { voiceModelSummary } from "./VoiceModelManagementPage";

export function VoiceModelAddPage() {
  useAppLocale();
  const settings = useVoiceStore(s => s.settings);
  const back = useSettingsUIStore(s => s.backModelRoute);
  const copy = appCopy.settings.modelManagement;
  const hosted = (settings?.models ?? []).filter(model =>
    model.state === null && model.provider_id !== "custom-voice" && !settings?.registered.includes(model.model_ref));
  const providers = [...new Map(hosted.map(model => [model.provider_id, model])).values()];
  const [provider, setProvider] = useState(providers[0]?.provider_id ?? "custom-voice");
  useVoiceDownloadPolling(true);

  function save(settings: VoiceSettings) {
    useVoiceStore.setState({ settings });
    void back();
  }

  return <ModelRouteFrame title={copy.addTitle}><SettingsPage>
    <SettingsSection id="voice-model-provider" kind="form" title={appCopy.settings.pageSections.modelProvider}>
      <SettingsSelect settingId="voice-model-provider" label={copy.provider} value={provider} onChange={setProvider}
        options={[...providers.map(model => ({ value: model.provider_id, label: model.provider_label,
          icon: <ProviderMark providerId={model.provider_id} besideProviderName /> })),
          { value: "custom-voice", label: appCopy.conversation.imageTools.custom }]} />
    </SettingsSection>
    <SettingsSection id="voice-model-add" kind="form" title={copy.model}>
      {provider === "custom-voice" ? <CustomVoiceModelForm onCancel={() => void back()} onSaved={save} /> :
        <HostedMediaModelForm key={provider} providerId={provider}
          models={hosted.filter(model => model.provider_id === provider).map(voiceModelSummary)}
          register={registerVoiceModel} onSaved={save} />}
    </SettingsSection>
  </SettingsPage></ModelRouteFrame>;
}
