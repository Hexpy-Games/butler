import { api } from "@/app/api";
import { appCopy } from "@/app/copy";

export { microphoneAccess, transcribeVoice } from "@/app/api";

export interface VoiceModel {
  model_ref: string;
  display_name: string;
  provider_id: string;
  provider_label: string;
  bytes: number | null;
  bytes_done: number;
  recommended: boolean;
  state: "missing" | "downloading" | "verifying" | "ready" | "failed" | null;
}

export interface VoiceSettings {
  enabled: boolean;
  selected: string | null;
  models: VoiceModel[];
  registered: string[];
}

export type VoiceSelection = { enabled: false } | { model_ref: string };
export interface CustomVoiceModel {
  display_name: string;
  api_base_url: string;
  model_id: string;
  api_key?: string;
}

export function voiceSettings(selection?: VoiceSelection) {
  return api<VoiceSettings>("/settings/voice", selection && { method: "PUT", body: JSON.stringify(selection) });
}

export function registerVoiceModel(model_ref: string, credential_id: string) {
  return api<VoiceSettings>("/settings/voice/registered", { method: "POST", body: JSON.stringify({ model_ref, credential_id }) });
}

export function unregisterVoiceModel(ref: string) {
  return api<VoiceSettings>(`/settings/voice/registered/${encodeURIComponent(ref)}`, { method: "DELETE" });
}

export function addCustomVoiceModel(body: CustomVoiceModel) {
  return api<VoiceSettings>("/settings/voice/custom", { method: "POST", body: JSON.stringify(body) });
}

export function voiceDownload(ref: string, method: "POST" | "DELETE") {
  return api<VoiceSettings>(`/settings/voice/downloads/${encodeURIComponent(ref)}`, { method });
}

export const voiceModelName = (model: VoiceModel) =>
  model.provider_id === "custom-voice" ? null : model.provider_label;

export const voiceModelDownloading = (model: VoiceModel) =>
  model.state === "downloading" || model.state === "verifying";

export const voiceMegabytes = (bytes: number) => Math.round(bytes / 1_000_000);

export function voiceDownloadProgress(model: VoiceModel) {
  const value = Math.round(100 * model.bytes_done / (model.bytes || 1));
  const size = appCopy.conversation.voice.size(voiceMegabytes(model.bytes ?? 0));
  return { value, meta: `${value}% · ${voiceMegabytes(model.bytes_done)} / ${size}` };
}
