import { useEffect, useState } from "react";
import { setAppCopyLanguage } from "@/app/copy.ts";
import { detectFirstRunLanguage, firstRunCopy, type FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { useButlerStore } from "@/app/store.ts";
import { savedConnection } from "./useConnectionCommit";
import { useFirstRunBack } from "./useFirstRunBack";
import { useFirstRunConnection } from "./useFirstRunConnection";
import { useFirstRunFinish } from "./useFirstRunFinish";
import { useFirstRunNames } from "./useFirstRunNames";
import { useFirstRunScreens, type FirstRunScreen, type FirstRunStep } from "./useFirstRunScreens";
import { useFirstRunStyle } from "./useFirstRunStyle";
import { useFirstRunVaultStep } from "./useFirstRunVaultStep";
import { useMemoryChoice } from "./useMemoryChoice";
import { usePersonalization } from "./usePersonalization";
import { useSetupReadiness } from "./useSetupReadiness";
import { useWelcomeConsent } from "./useWelcomeConsent";

/**
 * `first-run`: every question of setup, ending in Butler. `consent`: a newer consent only. `rerun`: from Settings,
 * cancellable.
 */
export type FirstRunMode = "first-run" | "consent" | "rerun";

function initialLanguage(mode: FirstRunMode): FirstRunLanguage {
  // A saved connection means the language was already chosen.
  if (mode !== "first-run" || savedConnection(true)) return useButlerStore.getState().settings.language;
  return detectFirstRunLanguage(typeof navigator === "undefined" ? [] : navigator.languages);
}

function initialScreen(mode: FirstRunMode): FirstRunScreen {
  if (mode === "consent") return "consent";
  return savedConnection(mode === "first-run") ? "finishing" : "welcome";
}

/** Each screen asks one thing and saves its own answer before moving on; what shows is what is stored. */
export function useFirstRunFlow({ mode, onComplete, onCancel }: {
  mode: FirstRunMode;
  onComplete: () => void;
  /** Rerun only: leave without changing anything. */
  onCancel?: () => void;
}) {
  const [language, setLanguage] = useState<FirstRunLanguage>(() => initialLanguage(mode));
  const copy = firstRunCopy[language];
  const screens = useFirstRunScreens(() => initialScreen(mode));
  const { screen } = screens;
  const setup = useSetupReadiness();
  const stored = usePersonalization(setup.readiness.status === "ready", screen);
  const names = useFirstRunNames({ stored, language, screens, saveFailed: copy.memoryChoice.saveFailed });
  const [focusStart, setFocusStart] = useState(false);
  const consent = useWelcomeConsent({
    language, onAgree: () => screens.go(mode === "first-run" ? "name" : "connect"),
  });
  const vaultStep = useFirstRunVaultStep(screens);
  const memory = useMemoryChoice({ setup, saveFailed: copy.memoryChoice.saveFailed, screens, onSaved: vaultStep.afterMemory });
  /** Where the AI step leads. A first run never goes past a missing name; an unread profile counts as missing. */
  const afterAi = (next: FirstRunScreen): FirstRunScreen =>
    mode === "first-run" && !stored.view?.profile.principal_name.trim() ? "name" : next;
  const ai = useFirstRunConnection({ mode, language, screens, setup, acceptedAt: consent.acceptedAt, afterAi, onCancel });
  const style = useFirstRunStyle({ screens, stored, language, address: names.address, saveFailed: copy.memoryChoice.saveFailed });
  const finish = useFirstRunFinish({ mode, language, connected: ai.commit.connected, stored, onComplete });
  const back = useFirstRunBack({ mode, screens, ai, memory, vaultStep, fork: style.fork, setFocusStart });

  useEffect(() => {
    if (ai.commit.connected) setLanguage(ai.commit.connected.settings.language);
  }, [ai.commit.connected]);
  useEffect(() => { setAppCopyLanguage(language); }, [language]);
  // A resumed connection is ready: go on once the stored name has been read, or could not be.
  useEffect(() => {
    if (screen !== "finishing" || !ai.commit.connected || (!stored.view && !stored.failed)) return;
    screens.go(afterAi("learn"));
  }, [screen, ai.commit.connected, stored.view, stored.failed]);

  // Import ①'s result is its own screen after the run; it opens once every chosen tool has run.
  const agentsDone = Boolean(ai.agentImport.result) && !ai.agentImport.error && !ai.agentImport.busy;
  const importKey = agentsDone ? "done" : ai.agentPicks.current?.key ?? "tools";
  const step: FirstRunStep = screen === "finishing" ? "connect" : screen;
  const connectKey = "cardId" in ai.view ? `${ai.view.kind}:${ai.view.cardId}` : ai.view.kind;
  const stageKey = step === "connect" ? `connect:${screen === "finishing" ? screen : connectKey}`
    : step === "import" ? `import:${importKey}` : step;

  return {
    mode, copy, language, setLanguage, screen, step, stageKey, agentsDone,
    ...ai, ...back,
    names, memory, style, finish, stored, consent,
    vault: vaultStep.vault,
    vaultOffered: vaultStep.vaultOffered,
    setScreen: (next: "memory" | "connect") => next === "memory" ? back.backToMemory() : screens.go(next),
    savingConsent: consent.savingConsent,
    focusStart,
    readiness: setup.readiness,
    retryPreparation: setup.retry,
    repairPreparation: setup.repair,
    agree: consent.agree,
    start: () => screens.go("consent"),
    decline: () => {
      consent.clearAcceptance();
      setFocusStart(true);
      screens.go("welcome");
    },
  };
}

export type FirstRunFlow = ReturnType<typeof useFirstRunFlow>;
