import type { useFirstRunConnection } from "./useFirstRunConnection";
import type { FirstRunMode } from "./useFirstRunFlow";
import type { FirstRunScreens } from "./useFirstRunScreens";
import type { useFirstRunVaultStep } from "./useFirstRunVaultStep";
import type { useMemoryChoice } from "./useMemoryChoice";

/** Where Back leads from each screen. A screen reached this way keeps its answers and waits. */
export function useFirstRunBack({ mode, screens, ai, memory, vaultStep, fork, setFocusStart }: {
  mode: FirstRunMode;
  screens: FirstRunScreens;
  ai: ReturnType<typeof useFirstRunConnection>;
  memory: ReturnType<typeof useMemoryChoice>;
  vaultStep: ReturnType<typeof useFirstRunVaultStep>;
  fork: "setUp" | "skip" | null;
  setFocusStart: (focus: boolean) => void;
}) {
  const first = mode === "first-run";
  const backToConnection = () => {
    ai.showConnection();
    screens.go("connect");
  };
  return {
    backToWelcome: () => {
      setFocusStart(true);
      screens.go("welcome");
    },
    backFromName: () => screens.go("consent"),
    backFromMemory: () => {
      memory.reset();
      vaultStep.forget();
      screens.go("name");
    },
    backToMemory: () => screens.go("memory"),
    /** A vault already answered is not asked again. */
    backFromConnect: () => screens.go(first ? vaultStep.unanswered ? "vault" : "memory" : "consent"),
    backFromFinishing: () => {
      ai.backToList();
      screens.go("connect");
    },
    backFromImport: backToConnection,
    backFromLearn: () => { if (ai.bring) screens.go("import"); else backToConnection(); },
    backFromPlace: () => screens.go("learn"),
    backFromFork: () => screens.go("place"),
    backFromTone: () => screens.go("fork"),
    backFromReady: () => { if (first) screens.go(fork === "setUp" ? "tone" : "fork"); else backToConnection(); },
  };
}
