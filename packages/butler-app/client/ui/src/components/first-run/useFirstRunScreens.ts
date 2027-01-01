import { useEffect, useRef, useState } from "react";

export type FirstRunStep = "welcome" | "consent" | "name" | "memory" | "vault" | "connect" | "import" | "learn" | "place" | "fork" | "tone" | "ready";

/** `finishing`: the AI step of a saved connection, waiting for the agent after a relaunch. */
export type FirstRunScreen = FirstRunStep | "finishing";

/** A picked answer shows selected this long before the screen moves. */
const PICKED_MS = 140;

/** The screen on show, and the one timer that moves to another. */
export function useFirstRunScreens(initial: () => FirstRunScreen) {
  const [screen, setScreen] = useState(initial);
  const visit = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const cancel = () => clearTimeout(timer.current);
  useEffect(() => cancel, []);
  return {
    screen,
    cancel,
    /** Moves at once; a pending move is dropped. */
    go: (next: FirstRunScreen) => {
      cancel();
      visit.current += 1;
      setScreen(next);
    },
    /** Runs `move` after a beat; a later pick or Back replaces it. */
    then: (move: () => void, ms = PICKED_MS) => {
      cancel();
      timer.current = setTimeout(move, ms);
    },
    /** True until the screen changes; for work that ends later. */
    here: () => {
      const at = visit.current;
      return () => visit.current === at;
    },
  };
}

export type FirstRunScreens = ReturnType<typeof useFirstRunScreens>;
