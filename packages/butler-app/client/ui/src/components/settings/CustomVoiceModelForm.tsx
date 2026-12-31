import { addCustomVoiceModel, type VoiceSettings } from "../voice/voiceApi";
import { CustomModelForm } from "./CustomImageModelForm";

export function CustomVoiceModelForm({ onCancel, onSaved }: {
  onCancel: () => void;
  onSaved: (settings: VoiceSettings) => void;
}) {
  return <CustomModelForm id="custom-voice" onCancel={onCancel} onSaved={onSaved} submit={addCustomVoiceModel} />;
}
