import { useEffect, useRef, useState } from "react";
import { api } from "@/app/api.ts";
import { suggestedPlace, type Place } from "@/app/places.ts";
import { useButlerStore } from "@/app/store.ts";
import type { SettingsView } from "@/app/types.ts";
import type { SaveThenMove } from "./useFirstRunStyle";

export type PlaceAnswer = "yes" | "other" | "later";

/** Saves `briefing_place` the way Settings > Briefing does: the city's id, or null for none. */
async function savePlace(id: string | null): Promise<void> {
  const saved = await api<Partial<SettingsView>>("/settings", { method: "PATCH", body: JSON.stringify({ briefing_place: id }) });
  const { settings, setSettings } = useButlerStore.getState();
  setSettings({ ...settings, ...saved });
}

/** The weather city: suggested from the time zone, saved only when the user chooses. */
export function useBriefingPlace({ screen, saveThenMove, next }: {
  screen: string;
  saveThenMove: SaveThenMove;
  next: () => void;
}) {
  const stored = useButlerStore((state) => state.settings.briefing_place);
  /** undefined while it is looked up; null when there is none. */
  const [suggested, setSuggested] = useState<Place | null | undefined>(undefined);
  const [answered, setAnswered] = useState<PlaceAnswer | null>(null);
  const [picked, setPicked] = useState<Place | null>(null);
  const wanted = (screen === "learn" || screen === "place") && suggested === undefined;
  useEffect(() => {
    if (!wanted) return;
    suggestedPlace().then(setSuggested).catch(() => setSuggested(null));
  }, [wanted]);
  /** A city was sent from this screen, so "not now" has something to clear even before it is stored. */
  const sent = useRef(false);
  const send = (id: string) => {
    sent.current = true;
    return savePlace(id);
  };
  const answer = answered ?? (stored ? (stored.id === suggested?.id ? "yes" : "other") : null);
  const chosen = picked ?? stored;
  const none = () => {
    setAnswered("later");
    setPicked(null);
    saveThenMove(async () => {
      if (sent.current || useButlerStore.getState().settings.briefing_place) await savePlace(null);
    }, next);
  };
  return {
    suggested,
    answer,
    chosen,
    saved: stored,
    pick: setPicked,
    yes: (place: Place) => {
      setAnswered("yes");
      setPicked(place);
      saveThenMove(() => send(place.id), next);
    },
    other: () => setAnswered("other"),
    later: none,
    next: () => { if (chosen) saveThenMove(() => send(chosen.id), next); },
  };
}
