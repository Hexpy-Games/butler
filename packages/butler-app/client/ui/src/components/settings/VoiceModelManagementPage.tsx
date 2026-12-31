import { appCopy } from "@/app/copy";
import { confirmAction } from "@/app/confirmation";
import type { AppModelSummary } from "@/app/types";
import { Tag } from "@/butler-ds";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { type VoiceModel, unregisterVoiceModel, voiceDownload, voiceDownloadProgress, voiceMegabytes, voiceModelDownloading } from "../voice/voiceApi";
import { useVoiceDownloadPolling, useVoiceStore } from "../voice/voiceStore";
import { ModelManagementPage } from "./ModelManagementPage";

export function voiceModelSummary(model: VoiceModel): AppModelSummary {
  const copy = appCopy.conversation;
  return {
    provider_id: model.provider_id,
    provider_label: model.state !== null ? copy.voice.local
      : model.provider_id === "custom-voice" ? copy.imageTools.custom : model.provider_label,
    display_name: model.display_name, model_ref: model.model_ref, model_id: model.model_ref.split("/").slice(1).join("/"),
    status: "available", default_reasoning_effort: "none", reasoning_efforts: [], token_estimator: "", runtime_supported: false,
  };
}

export function VoiceModelManagementPage() {
  const settings = useVoiceStore(s => s.settings);
  const openAdd = useSettingsUIStore(s => s.openVoiceModelAdd);
  const models = (settings?.models ?? []).filter(model =>
    model.state !== null && (model.state !== "missing" || model.bytes_done > 0) || settings?.registered.includes(model.model_ref));
  const copy = appCopy.settings.modelManagement;
  useVoiceDownloadPolling(true);

  async function remove(model: AppModelSummary) {
    if (!await confirmAction(copy.deleteConfirm(model.display_name), {
      title: appCopy.common.delete, confirmLabel: appCopy.common.delete, destructive: true,
    })) throw new Error("Deletion cancelled");
    const local = models.some(item => item.model_ref === model.model_ref && item.state !== null);
    const settings = local ? await voiceDownload(model.model_ref, "DELETE") : await unregisterVoiceModel(model.model_ref);
    useVoiceStore.setState({ settings });
  }

  return <ModelManagementPage models={models.map(voiceModelSummary)} onAdd={openAdd} onDelete={remove}
    modelTag={model => {
      const item = models.find(item => item.model_ref === model.model_ref);
      if (item?.bytes == null) return;
      const voice = appCopy.conversation.voice;
      const label = voiceModelDownloading(item) || item.state === "missing" ? voiceDownloadProgress(item).meta
        : item.state === "failed" ? voice.downloadFailed : voice.size(voiceMegabytes(item.bytes));
      return <Tag ariaLabel={label}>{label}</Tag>;
    }} showTokenCaption={false} sectionId="registered-voice-models" title={appCopy.conversation.voice.title} />;
}
