import { useEffect, useRef, useState } from "react";
import { notifyError } from "@/app/notifications.ts";
import { memoryModelChoice } from "@/app/setupReadiness.ts";
import type { FirstRunScreens } from "./useFirstRunScreens";
import type { SetupReadinessController } from "./useSetupReadiness";

export type MemoryChoice = "on" | "off";

/** The memory question: a pick is saved (once the agent can) and moves on; only "on" starts the download. */
export function useMemoryChoice({ setup, saveFailed, screens, onSaved }: {
  setup: SetupReadinessController;
  saveFailed: string;
  screens: FirstRunScreens;
  onSaved: () => void;
}) {
  const [picked, setPicked] = useState<MemoryChoice | null>(null);
  /** Chosen and waiting for the agent; `moving` also covers the beat before that. */
  const [queued, setQueued] = useState<{ value: MemoryChoice; still: () => boolean } | null>(null);
  const [moving, setMoving] = useState(false);
  /** A choice is being written: another pick would race it, so it is ignored. */
  const posting = useRef(false);
  const model = setup.readiness.memory_model;
  const value = picked ?? memoryModelChoice(model);
  /** The agent answers readiness before a choice can be saved. */
  const available = Boolean(model);
  useEffect(() => {
    if (!queued || !available) return;
    setQueued(null);
    posting.current = true;
    setup.chooseModel(queued.value === "on").then(() => { if (queued.still()) onSaved(); })
      .catch((error: unknown) => notifyError(error, saveFailed, { id: "first-run-memory" }))
      .finally(() => { posting.current = false; setMoving(false); });
  }, [queued, available]);
  const save = (choice: MemoryChoice) => setQueued({ value: choice, still: screens.here() });
  return {
    value,
    saving: moving,
    available,
    sizeMB: model && model.bytes_total > 0 ? Math.round(model.bytes_total / 1_000_000) : undefined,
    pick: (choice: MemoryChoice) => {
      if (posting.current) return;
      setPicked(choice);
      setMoving(true);
      screens.then(() => save(choice));
    },
    next: () => { if (value) { setMoving(true); save(value); } },
    /** Back drops a choice that has not been saved yet. */
    reset: () => { setQueued(null); setMoving(false); },
  };
}
