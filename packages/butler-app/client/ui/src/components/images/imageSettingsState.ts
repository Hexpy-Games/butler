import { create } from "zustand";
import { useEffect } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { useComposerStore } from "../conversation/composerStore";
import { getImageSettings, type ImageSettings } from "./imageApi";

export const useImageSettingsState = create<{ settings?: ImageSettings }>(() => ({}));
let reading: Promise<void> | undefined;
export function refreshImageSettings(): Promise<void> {
  reading ??= getImageSettings().then(settings => { useImageSettingsState.setState({ settings }); }).finally(() => { reading = undefined; });
  return reading;
}
/** An edit runs on the selected image model, whichever model made the picture. */
export function useImageEditBlocked(): string | undefined {
  useAppLocale();
  const settings = useImageSettingsState(s => s.settings);
  const readOnly = useComposerStore(s => s.accessMode) === "read_only";
  useEffect(() => { if (!settings) void refreshImageSettings().catch(() => {}); }, [settings]);
  const copy = appCopy.conversation.imageTools;
  if (readOnly) return copy.readOnly;
  if (!settings) return undefined; // Not read yet: the agent still checks the call.
  const { selected, models } = settings;
  // As the agent's resolve_image_model: only a custom endpoint may go without a key.
  if (!selected || (!selected.credential_id && selected.provider_id !== "custom-image")) return copy.noModel;
  return models.find(model => model.model_ref === selected.model_ref)?.edit === false ? copy.editUnsupported : undefined;
}
