import { useEffect } from "react";
import { setSettingsHandoff, type SettingsWindowPlace } from "@/app/settingsWindow";
import { useButlerStore } from "@/app/store";
import { useOnboardingStore } from "@/stores/onboardingStore";
import { settingsHoldVoice } from "../../voice/voiceStore";
import { takeSettingsHandoff } from "./settingsHandoff";

function goTo({ view, sessionId, title, setup }: SettingsWindowPlace) {
  const store = useButlerStore.getState();
  if (setup) useOnboardingStore.getState().openRerun();
  else if (sessionId) store.openSession(sessionId, title);
  else if (view) store.setView(view);
}

/** The main window while settings are open in theirs: nothing in it answers, and links out of settings land here. */
export function useSettingsWindowHost(): void {
  useEffect(() => {
    const bridge = window.butlerSettingsWindow;
    if (!bridge) return;
    setSettingsHandoff(takeSettingsHandoff);
    let focused: Element | null = null;
    const hold = (held: boolean) => {
      if (held) focused = document.activeElement;
      document.body.inert = held;
      settingsHoldVoice(held);
      if (!held && focused instanceof HTMLElement) focused.focus({ preventScroll: true });
    };
    const offHeld = bridge.onHeld(hold);
    void bridge.held().then((held) => { if (held === true) hold(true); });
    const offLeft = bridge.onLeft(goTo);
    return () => { offHeld(); offLeft(); document.body.inert = false; };
  }, []);
}
