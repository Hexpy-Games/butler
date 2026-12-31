import type { ReactNode } from "react";
import type { AppCopy } from "../../app/copy.ts";
import type {
  ProfilingMode,
  SettingsView as SettingsData,
  StatusTone,
} from "../../app/types.ts";
import type { SettingsSectionId } from "../../app/types.ts";

export type SettingsCopy = AppCopy["settings"];
export type SettingsUpdatePayload = Omit<Partial<SettingsData>, "browser" | "web_search" | "wallpaper" | "briefing_place" | "conversation_background" | "composer_decoration"> & {
  briefing_place?: string | SettingsData["briefing_place"];
  browser?: { browsing_agent: string };
  web_search?: Partial<SettingsData["web_search"]> & { api_key?: string };
  /** Any subset of the setting; the gateway keeps the rest. */
  wallpaper?: Partial<SettingsData["wallpaper"]>;
  conversation_background?: Partial<SettingsData["conversation_background"]>;
  composer_decoration?: Partial<SettingsData["composer_decoration"]>;
  default_project_folder_selection_token?: string;
};
export type SettingsUpdate = (partial: SettingsUpdatePayload) => Promise<void>;
export type SettingsLocalMessage = { tone: StatusTone; label: string };
export type PersonalizationDraft = {
  persona: string;
  eol: string;
  responseLanguage: "en" | "ko";
  personaPreset: string;
  profile: {
    butler_nickname: string;
    principal_name: string;
    preferred_address: string;
  };
  profiling: {
    mode: ProfilingMode;
    extractorModel: string;
    extractorReasoningEffort: SettingsData["reasoning_effort"];
  };
};

export interface SettingsSectionDescriptor {
  id: SettingsSectionId;
  label: string;
  description: string;
  aliases: string[];
  icon: ReactNode;
}

export type SettingsSectionGroupId =
  | "personal"
  | "butler"
  | "devices-security"
  | "extensions"
  | "app";

export interface SettingsSectionGroupDescriptor {
  id: SettingsSectionGroupId;
  label: string;
  sections: SettingsSectionDescriptor[];
}
