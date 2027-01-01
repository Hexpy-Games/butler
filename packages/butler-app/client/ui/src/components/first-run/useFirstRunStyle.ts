import { useRef, useState } from "react";
import type { FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { notifyError } from "@/app/notifications.ts";
import type { Personalization } from "./usePersonalization";
import { useBriefingPlace } from "./useBriefingPlace";
import type { FirstRunScreens } from "./useFirstRunScreens";
import { useToneChoice } from "./useToneChoice";

/**
 * Saves, shows the picked answer, then moves, unless the save failed or the user went elsewhere. Saves run one after
 * another, so the last answer is the one stored.
 */
export type SaveThenMove = (save: () => Promise<void>, move: () => void) => void;

/** The questions after the AI step: profile building, the weather city, the fork and the name and tone. */
export function useFirstRunStyle({ screens, stored, language, address, saveFailed }: {
  screens: FirstRunScreens;
  stored: Personalization;
  language: FirstRunLanguage;
  address: string;
  saveFailed: string;
}) {
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const saveThenMove: SaveThenMove = (save, move) => {
    const still = screens.here();
    const saved = queue.current.then(save).then(() => true, (error: unknown) => {
      notifyError(error, saveFailed, { id: "first-run-choice" });
      return false;
    });
    queue.current = saved;
    screens.then(() => void saved.then((ok) => { if (ok && still()) move(); }));
  };
  const [learned, setLearned] = useState<boolean | null>(null);
  const [fork, setFork] = useState<"setUp" | "skip" | null>(null);
  const mode = stored.view?.profiling.mode;
  const learn = {
    /** The stored "off" can't be told from "never asked": it shows only when answered here. */
    answer: learned ?? (mode && mode !== "off" ? true : null),
    pick: (yes: boolean) => {
      setLearned(yes);
      saveThenMove(() => stored.save({ profiling: { mode: yes ? "basic" : "off" } }), () => screens.go("place"));
    },
  };
  const place = useBriefingPlace({ screen: screens.screen, saveThenMove, next: () => screens.go("fork") });
  const tone = useToneChoice({ stored, language, address, saveThenMove, next: () => screens.go("ready") });
  return {
    learn,
    place,
    tone,
    fork,
    pickFork: (choice: "setUp" | "skip") => {
      setFork(choice);
      screens.then(() => screens.go(choice === "setUp" ? "tone" : "ready"));
    },
  };
}
