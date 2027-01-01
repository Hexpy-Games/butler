import { useState } from "react";
import { SetupStage } from "@/butler-ds";
import { useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import { resolveAppearanceTheme } from "@/app/utils.ts";
import { WindowControls } from "@/components/layout/WindowControls";
import { useSystemThemePreference } from "@/hooks/useSystemThemePreference.ts";
import { FirstRunAgentStep } from "./FirstRunAgentStep";
import { useSetupScene } from "./useSetupSceneReady";
import { FirstRunConsent } from "./FirstRunConsent";
import { FirstRunConnect } from "./FirstRunConnect";
import { FirstRunVault } from "./FirstRunVault";
import { FirstRunMemory } from "./FirstRunMemory";
import { FirstRunNames } from "./FirstRunNames";
import { FirstRunPlace } from "./FirstRunPlace";
import { FirstRunStyle } from "./FirstRunStyle";
import { FirstRunWelcome } from "./FirstRunWelcome";
import { FirstRunReady } from "./FirstRunReady";
import { useFirstRunFlow, type FirstRunFlow, type FirstRunMode } from "./useFirstRunFlow";
import type { FirstRunStep } from "./useFirstRunScreens";

export type { FirstRunMode };

interface FirstRunSetupProps {
  mode: FirstRunMode;
  onComplete: () => void;
  /** Rerun from Settings: leave without changes. */
  onCancel?: () => void;
}

/** Which of the three dots a screen belongs to: before the AI, the AI and the import, what follows. */
const PARTS: Record<FirstRunStep, number> = {
  welcome: 0, consent: 0, name: 0, memory: 0, vault: 0, connect: 1, import: 1, learn: 2, place: 2, fork: 2, tone: 2, ready: 2,
};

/** First run: Butler asks one thing per screen. The agent prepares in the background; a newer consent version opens the consent step. */
export function FirstRunSetup({ mode, onComplete, onCancel }: FirstRunSetupProps) {
  useAppLocale();
  const flow = useFirstRunFlow({ mode, onComplete, onCancel });
  const appearance = useButlerStore((state) => state.settings.appearance_theme);
  const tone = resolveAppearanceTheme(appearance, useSystemThemePreference());
  // The stage renders at once; the intro waits for a visible window, or settles still when the window stays unseen.
  const scene = useSetupScene();
  // Ink intro, from the setup state at mount: the full intro only on a fresh first run that starts at welcome (still
  // print when the window stays unseen); Settings re-run keeps the still print; a resumed setup (consent saved, or a
  // later first step) starts on the drift with no ink (none), also when it goes back to welcome.
  const [fresh] = useState(() => mode === "first-run" && flow.step === "welcome" && !useButlerStore.getState().settings.onboarding?.accepted_at);
  const intro = fresh ? (scene !== "still" ? "full" : "rerun") : mode === "rerun" ? "rerun" : "none";
  const parts = mode === "first-run" ? { part: PARTS[flow.step], partLabel: flow.copy.part(PARTS[flow.step] + 1) } : {};
  return (
    <SetupStage
      {...parts}
      // Every setup link (provider key pages, help) opens in the user's own browser and sessions, never an in-app tab.
      data-butler-link-target="external"
      data-first-run-screen={flow.step}
      data-test-class="first-run-setup"
      title={flow.copy.product}
      tone={tone}
      intro={intro}
      introHeld={scene === "hold"}
      stepKey={flow.stageKey}
      windowControls={<WindowControls />}
    >
      <FirstRunScreenView flow={flow} />
    </SetupStage>
  );
}

function FirstRunScreenView({ flow }: { flow: FirstRunFlow }) {
  switch (flow.step) {
    case "welcome": return <FirstRunWelcome flow={flow} />;
    case "consent": return <FirstRunConsent flow={flow} />;
    case "name": return <FirstRunNames flow={flow} />;
    case "memory": return <FirstRunMemory flow={flow} />;
    case "vault": return <FirstRunVault flow={flow} />;
    case "connect": return <FirstRunConnect flow={flow} />;
    case "import": return <FirstRunAgentStep flow={flow} />;
    case "place": return <FirstRunPlace flow={flow} />;
    case "ready": return <FirstRunReady flow={flow} />;
    default: return <FirstRunStyle flow={flow} screen={flow.step} />;
  }
}
