import { useState } from "react";
import { appLocaleFromLanguage, getAppCopy } from "@/app/copy.ts";
import type { FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { TONE_IDS } from "@/app/personaTones.ts";
import type { PersonalizationView, UpdatePersonalizationRequest } from "@/app/types.ts";
import type { Personalization } from "./usePersonalization";

/** The card of a tone that matches no preset: the document as it was at the start. */
export const CURRENT_TONE = "current";

/** Butler's name and tone, chosen by reading the same moment said each way. Nothing is written until Next. */
export function useToneChoice({ stored, language, address, saveThenMove, next }: {
  stored: Personalization;
  language: FirstRunLanguage;
  address: string;
  saveThenMove: (save: () => Promise<void>, move: () => void) => void;
  next: () => void;
}) {
  const [picked, setPicked] = useState<string | null>(null);
  const [typed, setTyped] = useState<string | null>(null);
  /** What the last screen lists: only a name and tone saved here. */
  const [savedTone, setSavedTone] = useState<{ me: string; tone: string } | null>(null);
  const { view, first } = stored;
  const copies = getAppCopy(appLocaleFromLanguage(language));
  const copy = copies.firstRun;
  const { personaPresetNames: names, personaPresetSpeech: speech } = copies.settings;
  const offersCurrent = Boolean(first && first.persona_preset === null);
  const ids = offersCurrent ? [CURRENT_TONE, ...TONE_IDS] : TONE_IDS;
  const selected = picked ?? view?.persona_preset?.id ?? (offersCurrent ? CURRENT_TONE : "butler");
  const me = typed ?? view?.profile.butler_nickname ?? "";
  const preset = view?.persona_presets.find((entry) => entry.name === selected);
  const ready = Boolean(view && (selected === CURRENT_TONE || preset));

  /** The persona to write, or nothing when the stored document already is the choice. */
  function persona(now: PersonalizationView): string | undefined {
    if (selected === CURRENT_TONE) return now.persona === first!.persona ? undefined : first!.persona;
    const saved = now.persona_preset;
    return saved?.id === preset!.name && saved.locale === preset!.locale ? undefined : preset!.content;
  }
  return {
    me,
    setMe: setTyped,
    selected,
    select: setPicked,
    ready,
    saved: savedTone,
    cards: ids.map((id) => ({ id, name: id === CURRENT_TONE ? copy.currentTone : names[id]! })),
    lines: ids.map((id) => id === CURRENT_TONE ? copy.currentToneLine : speech[id]!.line(me.trim() || copy.product, address)),
    at: Math.max(0, ids.indexOf(selected)),
    nameOf: (id: string) => id === CURRENT_TONE ? copy.currentTone : names[id]!,
    submit: () => {
      if (!ready) return;
      const nickname = me.trim(), tone = selected;
      saveThenMove(async () => {
        const content = persona(stored.latest()!);
        const patch: UpdatePersonalizationRequest = { profile: { butler_nickname: nickname }, ...(content === undefined ? {} : { persona: content }) };
        await stored.save(patch);
        setSavedTone({ me: nickname, tone });
      }, next);
    },
  };
}
