import { useEffect, useState } from "react";
import { chromeEnvironment } from "@/app/chromeEnvironment.ts";
import { useAppLocale } from "@/app/copy.ts";
import { nativePlatform } from "@/app/nativeNotifications.ts";
import type { SettingsWindowRequest } from "@/app/settingsWindow";
import { useButlerStore } from "@/app/store.ts";
import { AdaptiveShell } from "@/butler-ds";
import { AppToaster } from "@/components/common/AppToaster.tsx";
import { ErrorBoundary } from "@/components/common/ErrorBoundary.tsx";
import { ButlerVaultPrompt } from "@/components/vault/ButlerVaultPrompt.tsx";
import { useAppBootstrap } from "@/hooks/useAppBootstrap.ts";
import { useAgentRuntimeState } from "@/hooks/useAgentRuntimeState.ts";
import { useTextSize } from "@/hooks/useTextSize";
import { useWorkspaceTheme } from "@/hooks/useWorkspaceTheme";
import { useOnboardingStore } from "@/stores/onboardingStore";
import { SettingsView } from "../SettingsView.tsx";
import { applySettingsHandoff } from "./settingsHandoff";

/** Opens the asked page; a link out of settings goes to the main window and closes this one. */
function useSettingsRequests(): boolean {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    const bridge = window.butlerSettingsWindow;
    const show = async (request: SettingsWindowRequest | null) => {
      await useButlerStore.getState().openSettings(request?.section);
      setReady(true);
      setTimeout(() => applySettingsHandoff(request?.handoff), 0);
    };
    void (bridge?.request() ?? Promise.resolve(null)).then(show);
    const offRequest = bridge?.onRequest((request) => void show(request));
    const offSetup = useOnboardingStore.subscribe(({ rerunOpen }) => { if (rerunOpen) void bridge?.leave({ setup: true }); });
    const offView = useButlerStore.subscribe((state, previous) => {
      if (previous.view.kind !== "settings" || state.view.kind === "settings") return;
      const moved = state.activeChatId !== previous.activeChatId;
      void bridge?.leave(moved ? { sessionId: state.activeChatId, title: state.activeChatTitle }
        : state.view.kind === "session" ? undefined : { view: state.view });
    });
    return () => { offRequest?.(); offSetup(); offView(); };
  }, []);
  return ready;
}

export function SettingsWindow() {
  useAppLocale();
  useTextSize(useButlerStore((state) => state.settings.text_size));
  useAppBootstrap();
  useAgentRuntimeState();
  const { theme } = useWorkspaceTheme();
  const ready = useSettingsRequests();
  return (
    <AdaptiveShell frame="cards" theme={theme} chromeEnvironment={chromeEnvironment()} platform={nativePlatform()}
      leftOpen={false} rightOpen={false} settingsActive data-test-class="settings-window">
      {ready ? <ErrorBoundary scope="settings"><SettingsView isActive windowed /></ErrorBoundary> : null}
      <ButlerVaultPrompt />
      <AppToaster />
    </AdaptiveShell>
  );
}
