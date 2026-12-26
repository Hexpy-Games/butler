import { DEFAULT_WEB_SEARCH_SETTINGS, EMPTY_SETTINGS } from "./constants.ts";
import type { SettingsView } from "./types.ts";
import { legacyWallpaperSetting, parseWallpaperSetting, parseConversationBackgroundSetting } from "./wallpaperSetting.ts";

const APP_SETTINGS_CACHE_KEY = "butler:settings:v1";

type UnknownRecord = Record<string, unknown>;

function isRecord(value: unknown): value is UnknownRecord {
  return Boolean(value && typeof value === "object" && !Array.isArray(value));
}

function normalizeHexColor(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const color = value.trim().toLocaleLowerCase("en-US");
  return /^#[0-9a-f]{6}$/u.test(color) ? color : null;
}

function normalizeThemeColors(
  value: unknown,
): SettingsView["main_screen_theme_custom_colors"] {
  if (!Array.isArray(value) || value.length !== 6) {
    return EMPTY_SETTINGS.main_screen_theme_custom_colors;
  }
  const colors = value.map(normalizeHexColor);
  return colors.every((color) => color !== null)
    ? (colors as SettingsView["main_screen_theme_custom_colors"])
    : EMPTY_SETTINGS.main_screen_theme_custom_colors;
}

function normalizeThemePreset(
  value: unknown,
): SettingsView["main_screen_theme_preset"] {
  if (
    value === "monochrome" ||
    value === "aurora" ||
    value === "bloom" ||
    value === "lavender" ||
    value === "morning" ||
    value === "custom"
  ) {
    return value;
  }
  return EMPTY_SETTINGS.main_screen_theme_preset;
}

function normalizeMainScreenTheme(
  value: unknown,
): SettingsView["main_screen_theme"] {
  if (value === "curtain") return "silk";
  return value === "none" || value === "bloom" || value === "silk" || value === "riso"
    ? value
    : EMPTY_SETTINGS.main_screen_theme;
}

function normalizeDesktopNotifications(
  value: unknown,
): SettingsView["desktop_notifications"] {
  const notifications = isRecord(value) ? value : {};
  return {
    enabled:
      typeof notifications.enabled === "boolean"
        ? notifications.enabled
        : EMPTY_SETTINGS.desktop_notifications.enabled,
    assistant_messages:
      typeof notifications.assistant_messages === "boolean"
        ? notifications.assistant_messages
        : EMPTY_SETTINGS.desktop_notifications.assistant_messages,
    task_completions:
      typeof notifications.task_completions === "boolean"
        ? notifications.task_completions
        : EMPTY_SETTINGS.desktop_notifications.task_completions,
  };
}

export function settingsWithDefaults(
  input: Partial<SettingsView> | unknown,
): SettingsView {
  const record = isRecord(input) ? input : {};
  const webSearch = isRecord(record.web_search) ? record.web_search : {};
  const modelFallback = isRecord(record.model_fallback)
    ? {
        enabled:
          typeof record.model_fallback.enabled === "boolean"
            ? record.model_fallback.enabled
            : EMPTY_SETTINGS.model_fallback.enabled,
        models: Array.isArray(record.model_fallback.models)
          ? record.model_fallback.models.filter(
              (model): model is string => typeof model === "string",
            )
          : EMPTY_SETTINGS.model_fallback.models,
      }
    : EMPTY_SETTINGS.model_fallback;
  const legacyTheme = {
    main_screen_theme: normalizeMainScreenTheme(record.main_screen_theme),
    main_screen_theme_preset: normalizeThemePreset(
      record.main_screen_theme_preset,
    ),
    main_screen_theme_custom_colors: normalizeThemeColors(
      record.main_screen_theme_custom_colors,
    ),
  };
  return {
    ...EMPTY_SETTINGS,
    ...(record as Partial<SettingsView>),
    ...legacyTheme,
    text_size: record.text_size === "large" || record.text_size === "larger" ? record.text_size : "default",
    reduce_motion: record.reduce_motion === true,
    github_status_enabled: record.github_status_enabled === true,
    show_thinking: record.show_thinking === true,
    collapse_message_box: record.collapse_message_box !== false,
    // Settings cached before the `wallpaper` key keep their legacy look.
    wallpaper:
      parseWallpaperSetting(record.wallpaper) ??
      legacyWallpaperSetting(legacyTheme),
    conversation_background: parseConversationBackgroundSetting(record.conversation_background) ?? EMPTY_SETTINGS.conversation_background,
    composer_decoration: {
      theme: isRecord(record.composer_decoration) && (record.composer_decoration.theme === "shoreline" || record.composer_decoration.theme === "cherry") ? record.composer_decoration.theme : "none",
      character: isRecord(record.composer_decoration) && typeof record.composer_decoration.character === "boolean" ? record.composer_decoration.character : true,
    },
    desktop_notifications: normalizeDesktopNotifications(
      record.desktop_notifications,
    ),
    desktop_tray_enabled:
      typeof record.desktop_tray_enabled === "boolean"
        ? record.desktop_tray_enabled
        : EMPTY_SETTINGS.desktop_tray_enabled,
    web_search: {
      ...DEFAULT_WEB_SEARCH_SETTINGS,
      ...(webSearch as Partial<SettingsView["web_search"]>),
    },
    model_fallback: modelFallback,
  };
}

export function readCachedSettings(
  fallback: SettingsView = EMPTY_SETTINGS,
): SettingsView {
  try {
    const storage = globalThis.localStorage;
    const raw = storage.getItem(APP_SETTINGS_CACHE_KEY);
    const settings = raw ? settingsWithDefaults(JSON.parse(raw)) : fallback;
    const initial = typeof window === "undefined" ? undefined : window.butlerApp?.initialTextSize;
    return initial ? { ...settings, text_size: initial } : settings;
  } catch {
    return fallback;
  }
}

export function writeCachedSettings(settings: SettingsView): void {
  try {
    globalThis.localStorage.setItem(
      APP_SETTINGS_CACHE_KEY,
      JSON.stringify(settingsWithDefaults(settings)),
    );
  } catch {
    // The cache only prevents visual flicker; storage failures can be ignored.
  }
}
