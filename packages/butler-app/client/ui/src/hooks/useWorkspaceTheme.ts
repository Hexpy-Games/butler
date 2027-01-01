import { chromeEnvironment } from "@/app/chromeEnvironment.ts";
import { useButlerStore } from "@/app/store.ts";
import { appShellTheme, isDraftChatId } from "@/app/utils.ts";
import { activeChatWallpaper } from "@/components/conversation/mainScreenTheme.ts";
import { useAppearanceTheme } from "@/stores/appearanceStore.ts";
import { useBrowserChromeThemeColor } from "./useBrowserChromeThemeColor.ts";
import { useNativeAppearanceTheme } from "./useNativeAppearanceTheme.ts";
import { useNativeShellPreferences } from "./useNativeShellPreferences.ts";
import { usePortalThemeClasses } from "./usePortalThemeClasses.ts";
import { useSystemThemePreference } from "./useSystemThemePreference.ts";
import { useWallpaperAppearance } from "./useWallpaperAppearance.ts";

export function useWorkspaceTheme() {
  const settings = useButlerStore((state) => state.settings);
  const navigation = useButlerStore((state) => state.navigation);
  const view = useButlerStore((state) => state.view);
  const activeChatId = useButlerStore((state) => state.activeChatId);
  const systemPrefersDark = useSystemThemePreference();
  // A real-time wallpaper may set light/dark (its scene tone) over the setting.
  useWallpaperAppearance();
  const appearance = useAppearanceTheme();
  const themeSettings = appearance === settings.appearance_theme ? settings : { ...settings, appearance_theme: appearance };
  useNativeAppearanceTheme(appearance);
  useNativeShellPreferences(settings);
  usePortalThemeClasses(themeSettings, systemPrefersDark);
  const newChatActive = view.kind === "session" && isDraftChatId(activeChatId);
  useBrowserChromeThemeColor({ active: newChatActive,
    dark: appearance === "dark" || (appearance === "system" && systemPrefersDark),
    enabled: chromeEnvironment() === "browser" });
  return { theme: appShellTheme(themeSettings, systemPrefersDark),
    transparentWorkspace: newChatActive && activeChatWallpaper(settings, navigation, activeChatId).source.kind !== "none" };
}
