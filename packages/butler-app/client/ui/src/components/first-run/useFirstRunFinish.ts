import { useRef, useState } from "react";
import { api } from "@/app/api.ts";
import type { FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { onboardingCompletedPatch } from "@/app/onboarding.ts";
import type { FirstRunProviderCardId } from "@/app/setupProviders.ts";
import { useButlerStore } from "@/app/store.ts";
import type { SettingsView } from "@/app/types.ts";
import type { FirstRunMode, FirstRunResult } from "./useFirstRunFlow";
import type { Personalization } from "./usePersonalization";

type Connected = { cardId: FirstRunProviderCardId; settings: SettingsView };

/** The reply language on the last screen; Start saves it and then marks setup complete. */
export function useFirstRunFinish({ mode, language, connected, stored, onComplete }: {
  mode: FirstRunMode;
  language: FirstRunLanguage;
  connected: Connected | null;
  stored: Personalization;
  onComplete: (result: FirstRunResult) => void;
}) {
  const [chosen, setReply] = useState<FirstRunLanguage | null>(null);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const inFlight = useRef(false);
  const { view } = stored;
  // A first run that never picked a reply language starts from the UI language.
  const unpicked = mode === "first-run" && !view?.response_language_explicit;
  const reply = chosen ?? (view ? unpicked ? language : view.response_language : undefined);
  const complete = async () => {
    if (!connected || !reply || inFlight.current) return;
    inFlight.current = true;
    setSaving(true);
    setFailed(false);
    try {
      await stored.save({ response_language: reply });
      const current = await api<SettingsView>("/settings");
      const now = new Date().toISOString();
      const patch = { language, ...onboardingCompletedPatch(current.onboarding, current.onboarding?.accepted_at ?? now, now) };
      const saved = await api<Partial<SettingsView>>("/settings", { method: "PATCH", body: JSON.stringify(patch) });
      useButlerStore.getState().setSettings({ ...current, ...patch, ...saved });
      onComplete({ cardId: connected.cardId });
    } catch {
      setFailed(true);
    } finally {
      inFlight.current = false;
      setSaving(false);
    }
  };
  return { reply, setReply, saving, failed, complete: () => void complete() };
}
