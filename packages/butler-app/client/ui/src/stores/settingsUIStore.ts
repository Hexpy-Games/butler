import { create } from "zustand";
import { api, apiErrorCode, selectProjectFolder } from "../app/api.ts";
import {
  DEFAULT_WEB_SEARCH_SETTINGS,
  EMPTY_SETTINGS,
} from "../app/constants.ts";
import { appCopy } from "../app/copy.ts";
import {
  notifyError,
  notifyLoading,
  notifyStatus,
} from "../app/notifications.ts";
import { profileMigrationFeedbackFromResult } from "../app/profileMigrationFeedback.ts";
import { useButlerStore } from "../app/store.ts";
import { legacyWallpaperSetting } from "../app/wallpaperSetting.ts";
import type {
  ChatGptSignInKind,
  ModelCatalogView,
  PersonalizationProfileMigrationResultView,
  PersonalizationProfileView,
  PersonalizationView,
  PersonaPresetView,
  ProviderAuthMethod,
  SettingsSectionId,
  SettingsView as SettingsData,
  UpdatePersonalizationRequest,
} from "../app/types.ts";
import type {
  PersonalizationDraft,
  SettingsLocalMessage,
  SettingsUpdatePayload,
} from "../components/settings/settingsTypes.ts";

export type SettingsModelRoute =
  | { page: "root" }
  | { page: "management" }
  | { page: "imageManagement" }
  | { page: "imageAdd" }
  | { page: "voiceManagement" }
  | { page: "voiceAdd" }
  | { page: "add" }
  | { page: "edit"; modelRef: string };

interface SettingsUIStore {
  // Settings draft state (UI-only, not persisted in useButlerStore)
  draft: SettingsData | null;
  /** The settings the draft was last synced to; draft fields that differ are unsaved edits. */
  baseline: SettingsData | null;
  setDraft: (draft: SettingsData) => void;

  // Personalization state (separate from settings)
  personalization: PersonalizationView | null;
  personalizationDraft: PersonalizationDraft;
  setPersonalizationDraft: (
    draft:
      | PersonalizationDraft
      | ((current: PersonalizationDraft) => PersonalizationDraft),
  ) => void;
  selectPersonaPreset: (presetName: string) => void;

  // UI state
  activeSection: SettingsSectionId;
  setActiveSection: (section: SettingsSectionId) => Promise<boolean>;
  chatgptSignInKind?: ChatGptSignInKind;
  requestedAuthMethod?: ProviderAuthMethod;
  modelRoute: SettingsModelRoute;
  modelRouteDirection: "forward" | "back";
  modelRouteLeaveGuard: (() => boolean | Promise<boolean>) | null;
  openModelManagement: () => void;
  openModelAdd: () => void;
  openImageModelManagement: () => void;
  openImageModelAdd: () => void;
  openVoiceModelManagement: () => void;
  openVoiceModelAdd: () => void;
  openModelEdit: (modelRef: string) => void;
  backModelRoute: () => Promise<void>;
  resetModelRoute: () => Promise<void>;
  setModelRouteLeaveGuard: (guard: (() => boolean | Promise<boolean>) | null) => void;
  saving: boolean;
  localMessage: SettingsLocalMessage | null;
  setLocalMessage: (message: SettingsLocalMessage | null) => void;

  // Actions
  initialize: (
    settings: SettingsData,
    initialSection?: SettingsSectionId | string,
  ) => Promise<void>;
  update: (
    partial: SettingsUpdatePayload,
    onSettingsChange: (settings: SettingsData) => void,
    options?: { optimistic?: Partial<SettingsData>; silent?: boolean },
  ) => Promise<void>;
  loadPersonalization: () => Promise<void>;
  savePersonalization: () => Promise<void>;
  importProfileMigration: (
    text: string,
  ) => Promise<PersonalizationProfileMigrationResultView | null>;
  chooseDefaultProjectFolder: (
    onSettingsChange: (settings: SettingsData) => void,
  ) => Promise<void>;
}

export const useSettingsUIStore = create<SettingsUIStore>((set, get) => ({
  // Initial state
  draft: null,
  baseline: null,
  personalization: null,
  personalizationDraft: {
    persona: "",
    eol: "",
    responseLanguage: "en",
    personaPreset: "custom",
    profile: emptyProfileDraft(),
    profiling: emptyProfilingDraft(),
  },
  activeSection: "general",
  modelRoute: { page: "root" },
  modelRouteDirection: "forward",
  modelRouteLeaveGuard: null,
  saving: false,
  localMessage: null,

  // Setters
  setDraft: (draft) => set({ draft }),
  setPersonalizationDraft: (draft) =>
    set((state) => ({
      personalizationDraft:
        typeof draft === "function" ? draft(state.personalizationDraft) : draft,
    })),
  selectPersonaPreset: (presetName) =>
    set((state) => {
      if (presetName === "custom") {
        return {
          personalizationDraft: {
            ...state.personalizationDraft,
            personaPreset: "custom",
          },
        };
      }
      const preset = personaPresetsFrom(state.personalization).find(
        (candidate) => candidate.name === presetName,
      );
      if (!preset) return state;
      return {
        personalizationDraft: {
          ...state.personalizationDraft,
          persona: editablePersonaText(preset.content),
          personaPreset: preset.name,
        },
      };
    }),
  setActiveSection: async (activeSection) => {
    const state = get();
    if (
      activeSection !== "models" &&
      state.modelRoute.page !== "root" &&
      !await canLeaveModelRoute(state.modelRouteLeaveGuard)
    ) {
      return false;
    }
    set({
      activeSection,
      ...(activeSection === "models"
        ? {}
        : {
            modelRoute: { page: "root" } as SettingsModelRoute,
            modelRouteDirection: "back" as const,
          }),
    });
    return true;
  },
  openModelManagement: () =>
    set({
      modelRoute: { page: "management" },
      modelRouteDirection: "forward",
    }),
  openModelAdd: () =>
    set({
      modelRoute: { page: "add" },
      modelRouteDirection: "forward",
    }),
  openImageModelManagement: () => set({ modelRoute: { page: "imageManagement" }, modelRouteDirection: "forward" }),
  openImageModelAdd: () => set({ modelRoute: { page: "imageAdd" }, modelRouteDirection: "forward" }),
  openVoiceModelManagement: () => set({ modelRoute: { page: "voiceManagement" }, modelRouteDirection: "forward" }),
  openVoiceModelAdd: () => set({ modelRoute: { page: "voiceAdd" }, modelRouteDirection: "forward" }),
  openModelEdit: (modelRef) =>
    set({
      modelRoute: { page: "edit", modelRef },
      modelRouteDirection: "forward",
    }),
  backModelRoute: async () => {
    const state = get();
    if (!await canLeaveModelRoute(state.modelRouteLeaveGuard)) return;
    set({
        modelRoute:
          state.modelRoute.page === "voiceAdd" ? { page: "voiceManagement" } :
          state.modelRoute.page === "imageAdd" ? { page: "imageManagement" } :
          state.modelRoute.page === "add" || state.modelRoute.page === "edit"
            ? { page: "management" }
            : { page: "root" },
        modelRouteDirection: "back",
    });
  },
  resetModelRoute: async () => {
    if (!await canLeaveModelRoute(get().modelRouteLeaveGuard)) return;
    set({
        modelRoute: { page: "root" },
        modelRouteDirection: "back",
        modelRouteLeaveGuard: null,
    });
  },
  setModelRouteLeaveGuard: (modelRouteLeaveGuard) =>
    set({ modelRouteLeaveGuard }),
  setLocalMessage: (localMessage) => set({ localMessage }),

  // Initialize - loads settings and personalization
  // Runs on open and on every app settings change (live events included):
  // the draft follows the new settings but keeps its unsaved edits.
  initialize: async (settings, initialSection = "general") => {
    const baseline = settingsDraftFrom(settings);
    set((state) => ({
      draft: rebaseSettingsDraft(state.draft, state.baseline, baseline),
      baseline,
      activeSection: initialSection as SettingsSectionId,
      ...(initialSection === "models"
        ? {}
        : {
            modelRoute: { page: "root" } as SettingsModelRoute,
            modelRouteDirection: "back" as const,
            modelRouteLeaveGuard: null,
          }),
    }));

    try {
      await get().loadPersonalization();
    } catch (error) {
      notifyError(error, appCopy.settings.errors.loadPersonalization, {
        id: "settings-personalization",
      });
    }
  },

  // The only loader of `personalization`: the draft follows the loaded view
  // unless it holds unsaved edits against the previous one.
  loadPersonalization: async () => {
    const personalization = await api<PersonalizationView>("/personalization");
    set((state) => ({
      personalization,
      personalizationDraft: personalizationDraftHasChanges(
        state.personalization,
        state.personalizationDraft,
      )
        ? state.personalizationDraft
        : draftFromPersonalization(personalization),
    }));
  },

  // Update settings
  update: async (partial, onSettingsChange, options) => {
    const previous = get().baseline;
    if (!get().draft) return;
    if (options?.optimistic && previous) {
      const next = settingsDraftFrom({ ...previous, ...options.optimistic });
      set({ draft: { ...get().draft!, ...options.optimistic } });
      onSettingsChange(next);
    }

    set({ saving: true, localMessage: null });
    try {
      const result = await api<SettingsData>("/settings", {
        method: "PATCH",
        body: JSON.stringify({
          ...partial,
          briefing_place: typeof partial.briefing_place === "object" && partial.briefing_place
            ? partial.briefing_place.id : partial.briefing_place,
        }),
      });
      const { draft, baseline } = get();
      const saved = settingsDraftFrom({ ...(baseline ?? draft), ...result } as SettingsData);
      set({
        draft: rebaseSettingsDraft(draft, baseline, saved, Object.keys(partial)),
        baseline: saved,
      });
      onSettingsChange(saved);
      if (!options?.silent) notifyStatus(appCopy.settings.saved, {
        id: "settings-update",
        tone: "ok",
      });
    } catch (error) {
      if (options?.optimistic && previous) {
        set({ draft: previous });
        onSettingsChange(previous);
      }
      notifyError(error, appCopy.settings.errors.saveFailed, {
        id: "settings-update",
      });
      if (apiErrorCode(error) === "settings_model_unavailable") {
        // The draft keeps the previous model; refresh the catalog so the
        // model pickers stop offering the one the gateway rejected.
        await refreshModelCatalogAfterRejection();
      }
    } finally {
      set({ saving: false });
    }
  },

  // Save personalization
  savePersonalization: async () => {
    const { personalization, personalizationDraft } = get();
    const payload = personalizationUpdatePayload(
      personalization,
      personalizationDraft,
    );
    set({ saving: true, localMessage: null });
    try {
      const saved = await api<PersonalizationView>("/personalization", {
        method: "PATCH",
        body: JSON.stringify(payload),
      });
      set({
        personalization: saved,
        personalizationDraft: draftFromPersonalization(saved),
      });
      notifyStatus(appCopy.settings.saved, {
        id: "personalization-update",
        tone: "ok",
      });
    } catch (error) {
      notifyError(error, appCopy.settings.errors.updatePersonalization, {
        id: "personalization-update",
      });
    } finally {
      set({ saving: false });
    }
  },

  importProfileMigration: async (text) => {
    set({ saving: true, localMessage: null });
    notifyLoading(appCopy.settings.descriptions.profileMigrationImporting, {
      id: "profile-migration",
    });
    try {
      const result = await api<PersonalizationProfileMigrationResultView>(
        "/personalization/profile-import",
        {
          method: "POST",
          body: JSON.stringify({ text }),
        },
      );
      const feedback = profileMigrationFeedbackFromResult(
        appCopy.settings,
        result,
      );
      set({
        personalization: result.personalization,
        personalizationDraft: draftFromPersonalization(result.personalization),
        localMessage: feedback,
      });
      notifyStatus(feedback.label, {
        id: "profile-migration",
        tone: feedback.tone,
      });
      return result;
    } catch (error) {
      notifyError(error, appCopy.settings.errors.profileMigration, {
        id: "profile-migration",
      });
      return null;
    } finally {
      set({ saving: false });
    }
  },

  // Choose default project folder
  chooseDefaultProjectFolder: async (onSettingsChange) => {
    try {
      const result = await selectProjectFolder();
      if (!result.folder_selection_token) return;
      await get().update(
        {
          default_project_folder_selection_token: result.folder_selection_token,
        },
        onSettingsChange,
      );
    } catch (error) {
      notifyError(error, appCopy.settings.errors.chooseFolder, {
        id: "settings-folder",
      });
    }
  },
}));

function draftFromPersonalization(
  personalization: PersonalizationView,
): PersonalizationDraft {
  const persona = personalization.persona ?? "";
  return {
    persona: editablePersonaText(persona),
    eol: personalization.eol ?? "",
    responseLanguage: personalization.response_language === "ko" ? "ko" : "en",
    personaPreset: resolvePersonaPreset(persona, personalization),
    profile: profileDraftFromPersonalization(personalization),
    profiling: profilingDraftFromPersonalization(personalization),
  };
}

export function personalizationDraftHasChanges(
  personalization: PersonalizationView | null,
  draft: PersonalizationDraft,
): boolean {
  if (!personalization) return false;
  const draftProfiling = draft.profiling ?? emptyProfilingDraft();
  return (
    personaDraftChanged(personalization, draft) ||
    draft.eol !== (personalization.eol ?? "") ||
    draft.responseLanguage !==
      (personalization.response_language === "ko" ? "ko" : "en") ||
    !profileDraftsEqual(
      draft.profile,
      profileDraftFromPersonalization(personalization),
    ) ||
    draftProfiling.mode !==
      profilingDraftFromPersonalization(personalization).mode ||
    draftProfiling.extractorModel !==
      profilingDraftFromPersonalization(personalization).extractorModel ||
    draftProfiling.extractorReasoningEffort !==
      profilingDraftFromPersonalization(personalization)
        .extractorReasoningEffort
  );
}

function personalizationUpdatePayload(
  personalization: PersonalizationView | null,
  draft: PersonalizationDraft,
): UpdatePersonalizationRequest {
  const payload: UpdatePersonalizationRequest = {};
  const draftProfiling = draft.profiling ?? emptyProfilingDraft();
  if (!personalization || personaDraftChanged(personalization, draft)) {
    payload.persona = personaPayloadFromDraft(draft, personalization);
  }
  if (!personalization || draft.eol !== (personalization.eol ?? "")) {
    payload.eol = draft.eol;
  }
  if (
    !personalization ||
    draft.responseLanguage !==
      (personalization.response_language === "ko" ? "ko" : "en")
  ) {
    payload.response_language = draft.responseLanguage;
  }
  if (
    !personalization ||
    !profileDraftsEqual(
      draft.profile,
      profileDraftFromPersonalization(personalization),
    )
  ) {
    payload.profile = draft.profile;
  }
  if (
    !personalization ||
    draftProfiling.mode !==
      profilingDraftFromPersonalization(personalization).mode ||
    draftProfiling.extractorModel !==
      profilingDraftFromPersonalization(personalization).extractorModel ||
    draftProfiling.extractorReasoningEffort !==
      profilingDraftFromPersonalization(personalization)
        .extractorReasoningEffort
  ) {
    const baseline = profilingDraftFromPersonalization(personalization);
    payload.profiling = {};
    if (!personalization || draftProfiling.mode !== baseline.mode) {
      payload.profiling.mode = draftProfiling.mode;
    }
    if (
      !personalization ||
      draftProfiling.extractorModel !== baseline.extractorModel
    ) {
      payload.profiling.extractor_model = draftProfiling.extractorModel;
    }
    if (
      !personalization ||
      draftProfiling.extractorReasoningEffort !==
        baseline.extractorReasoningEffort
    ) {
      payload.profiling.extractor_reasoning_effort =
        draftProfiling.extractorReasoningEffort;
    }
  }
  return payload;
}

function personaDraftChanged(
  personalization: PersonalizationView,
  draft: PersonalizationDraft,
): boolean {
  return (
    draft.persona !== editablePersonaText(personalization.persona ?? "") ||
    draft.personaPreset !==
      resolvePersonaPreset(personalization.persona ?? "", personalization)
  );
}

function personaPayloadFromDraft(
  draft: PersonalizationDraft,
  personalization: PersonalizationView | null,
): string {
  const preset = personaPresetsFrom(personalization).find(
    (candidate) => candidate.name === draft.personaPreset,
  );
  if (
    preset &&
    editablePersonaText(preset.content).trim() === draft.persona.trim()
  ) {
    return preset.content;
  }
  return draft.persona;
}

function profileDraftsEqual(
  left: PersonalizationDraft["profile"],
  right: PersonalizationDraft["profile"],
): boolean {
  return (
    left.butler_nickname === right.butler_nickname &&
    left.principal_name === right.principal_name &&
    left.preferred_address === right.preferred_address
  );
}

function profileDraftFromPersonalization(
  personalization: PersonalizationView | null,
): PersonalizationDraft["profile"] {
  const profile = personalization?.profile;
  if (!isPersonalizationProfile(profile)) return emptyProfileDraft();
  return {
    butler_nickname: profile.butler_nickname,
    principal_name: profile.principal_name,
    preferred_address: profile.preferred_address,
  };
}

function emptyProfileDraft(): PersonalizationDraft["profile"] {
  return {
    butler_nickname: "",
    principal_name: "",
    preferred_address: "",
  };
}

function sameSetting(left: unknown, right: unknown): boolean {
  return left === right || JSON.stringify(left) === JSON.stringify(right);
}

/**
 * `next` plus the draft's unsaved edits: fields that differ from the baseline
 * the draft was synced to, except the `saved` ones, which take `next`.
 */
function rebaseSettingsDraft(
  draft: SettingsData | null,
  baseline: SettingsData | null,
  next: SettingsData,
  saved: readonly string[] = [],
): SettingsData {
  if (!draft || !baseline) return next;
  const rebased: Record<string, unknown> = { ...next };
  for (const [key, value] of Object.entries(draft)) {
    if (saved.includes(key)) continue;
    if (!sameSetting(value, baseline[key as keyof SettingsData])) rebased[key] = value;
  }
  return rebased as unknown as SettingsData;
}

function settingsDraftFrom(settings: SettingsData): SettingsData {
  return {
    ...settings,
    timezone:
      typeof settings.timezone === "string" && settings.timezone.trim()
        ? settings.timezone
        : "UTC",
    consolidation_reasoning_effort:
      settings.consolidation_reasoning_effort ?? settings.reasoning_effort,
    main_screen_theme:
      settings.main_screen_theme ?? EMPTY_SETTINGS.main_screen_theme,
    main_screen_theme_preset:
      settings.main_screen_theme_preset ??
      EMPTY_SETTINGS.main_screen_theme_preset,
    main_screen_theme_custom_colors:
      settings.main_screen_theme_custom_colors ??
      EMPTY_SETTINGS.main_screen_theme_custom_colors,
    wallpaper: settings.wallpaper ?? legacyWallpaperSetting(settings),
    conversation_background: settings.conversation_background ?? EMPTY_SETTINGS.conversation_background,
    composer_decoration: settings.composer_decoration ?? EMPTY_SETTINGS.composer_decoration,
    web_search: {
      ...DEFAULT_WEB_SEARCH_SETTINGS,
      ...(settings.web_search ?? {}),
    },
  };
}

function profilingDraftFromPersonalization(
  personalization: PersonalizationView | null,
): PersonalizationDraft["profiling"] {
  const mode = personalization?.profiling?.mode;
  const extractorModel = personalization?.profiling?.extractor_model;
  const extractorReasoningEffort =
    personalization?.profiling?.extractor_reasoning_effort;
  return {
    mode: mode === "basic" || mode === "deep" ? mode : "off",
    extractorModel:
      typeof extractorModel === "string" && extractorModel.trim()
        ? extractorModel
        : "default",
    extractorReasoningEffort:
      extractorReasoningEffort === "default" ||
      extractorReasoningEffort === "none" ||
      extractorReasoningEffort === "minimal" ||
      extractorReasoningEffort === "low" ||
      extractorReasoningEffort === "medium" ||
      extractorReasoningEffort === "high" ||
      extractorReasoningEffort === "xhigh" ||
      extractorReasoningEffort === "max"
        ? extractorReasoningEffort
        : "medium",
  };
}

function emptyProfilingDraft(): PersonalizationDraft["profiling"] {
  return {
    mode: "off",
    extractorModel: "default",
    extractorReasoningEffort: "medium",
  };
}

function isPersonalizationProfile(
  value: unknown,
): value is PersonalizationProfileView {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const profile = value as Partial<PersonalizationProfileView>;
  return (
    typeof profile.butler_nickname === "string" &&
    typeof profile.principal_name === "string" &&
    typeof profile.preferred_address === "string"
  );
}

function resolvePersonaPreset(
  persona: string,
  personalization: PersonalizationView,
): string {
  const presets = personaPresetsFrom(personalization);
  const base =
    readFrontmatterField(persona, "base") ??
    readFrontmatterField(persona, "name");
  if (
    base &&
    base !== "active" &&
    presets.some((preset) => preset.name === base)
  ) {
    return base;
  }
  const exact = presets.find(
    (preset) =>
      preset.content.trim() === persona.trim() ||
      editablePersonaText(preset.content).trim() ===
        editablePersonaText(persona).trim(),
  );
  return exact?.name ?? "custom";
}

function personaPresetsFrom(
  personalization: PersonalizationView | null,
): PersonaPresetView[] {
  return Array.isArray(personalization?.persona_presets)
    ? personalization.persona_presets
    : [];
}

function readFrontmatterField(text: string, field: string): string | null {
  const frontmatter = personaFrontmatter(text);
  if (!frontmatter) return null;
  const match = frontmatter.match(new RegExp(`^${field}:\\s*([^\\n]+)`, "mu"));
  return match?.[1]?.trim().replace(/^"|"$/gu, "") ?? null;
}

export function editablePersonaText(text: string): string {
  const frontmatter = text.match(/^---\r?\n[\s\S]*?\r?\n---(?:\r?\n){0,2}/u);
  return frontmatter ? text.slice(frontmatter[0].length) : text;
}

function canLeaveModelRoute(guard: (() => boolean | Promise<boolean>) | null) {
  return guard ? guard() : true;
}

function personaFrontmatter(text: string): string | null {
  const match = text.match(/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/u);
  return match?.[1] ?? null;
}

async function refreshModelCatalogAfterRejection(): Promise<void> {
  try {
    const catalog = await api<ModelCatalogView>("/model-catalog");
    useButlerStore.getState().setModelCatalog(catalog);
  } catch {
    // The localized rejection toast already told the user what to do; a stale
    // catalog only means the next pick may be rejected the same way.
  }
}
