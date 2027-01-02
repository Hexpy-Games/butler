import { useEffect, useRef, useState } from "react";
import { api } from "@/app/api.ts";
import type { PersonalizationView, UpdatePersonalizationRequest } from "@/app/types.ts";

/** The screens that show stored personalization; each reads it again. */
const READING: readonly string[] = ["welcome", "consent", "name", "finishing", "learn", "tone", "ready"];

/** The stored names, profile building, tone and reply language. `first` is the first read of this setup. */
export function usePersonalization(agentReady: boolean, screen: string) {
  const [view, setView] = useState<PersonalizationView | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const first = useRef<PersonalizationView | null>(null);
  const latest = useRef<PersonalizationView | null>(null);
  const keep = (next: PersonalizationView) => {
    first.current ??= next;
    latest.current = next;
    setView(next);
    setFailed(false);
  };
  const reading = READING.includes(screen) ? screen : "";
  useEffect(() => {
    if (!reading) return undefined;
    let cancelled = false;
    // A failure of an earlier read, such as one before the agent was ready, is not this read's answer.
    setFailed(false);
    api<PersonalizationView>("/personalization").then((next) => { if (!cancelled) keep(next); })
      .catch(() => { if (!cancelled) setFailed(true); });
    return () => { cancelled = true; };
  }, [reading, agentReady, attempt]);
  return {
    view,
    first: first.current,
    /** The newest view, for a save that waited behind another. */
    latest: () => latest.current,
    failed,
    reload: () => { setFailed(false); setAttempt((count) => count + 1); },
    save: async (patch: UpdatePersonalizationRequest) => {
      keep(await api<PersonalizationView>("/personalization", { method: "PATCH", body: JSON.stringify(patch) }));
    },
  };
}

export type Personalization = ReturnType<typeof usePersonalization>;
