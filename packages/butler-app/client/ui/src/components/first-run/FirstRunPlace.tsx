import { useCallback, useRef } from "react";
import { appCopy } from "@/app/copy.ts";
import { placeOptions, searchPlaces, type Place } from "@/app/places.ts";
import {
  Field,
  FieldLabel,
  Inline,
  MapPin,
  Minus,
  Search,
  SetupAnswer,
  SetupAnswers,
  SetupStageSheet,
  SetupWizardStepAction,
  Spinner,
  Typo,
} from "@/butler-ds";
import { SearchableSelect } from "../settings/SearchableSelect";
import { FirstRunStepCard } from "./FirstRunStepCard";
import type { FirstRunFlow } from "./useFirstRunFlow";

/** The weather city: the time zone's suggestion as answers, or the picker alone when there is none. */
export function FirstRunPlace({ flow }: { flow: FirstRunFlow }) {
  const { copy, style: { place } } = flow;
  const { suggested } = place;
  const next = <SetupWizardStepAction forward disabled={!place.chosen} onClick={place.next}>{copy.next}</SetupWizardStepAction>;
  if (suggested === undefined) return (
    <FirstRunStepCard flow={flow} title={copy.placeTitle} description={copy.placeBody} onBack={flow.backFromPlace}>
      <Inline role="status"><Spinner size={14} /><Typo.Caption tone="secondary">{copy.import.searching}</Typo.Caption></Inline>
    </FirstRunStepCard>
  );
  if (suggested === null) return (
    <FirstRunStepCard flow={flow} title={copy.placeTitle} description={copy.placeBody} onBack={flow.backFromPlace}
      actions={<><SetupWizardStepAction variant="ghost" onClick={place.later}>{copy.placeLater}</SetupWizardStepAction>{next}</>}>
      <PlacePicker flow={flow} />
    </FirstRunStepCard>
  );
  return (
    <FirstRunStepCard flow={flow} title={copy.placeAsk(suggested.name)} description={copy.placeBody} onBack={flow.backFromPlace}
      actions={place.answer === "other" ? next : undefined}>
      <SetupAnswers columns={3} labelledBy="first-run-step-title">
        <SetupAnswer icon={<MapPin size="md" />} title={copy.placeYes} selected={place.answer === "yes"} onClick={() => place.yes(suggested)} />
        <SetupAnswer icon={<Search size="md" />} title={copy.placeOther} selected={place.answer === "other"} onClick={place.other} />
        <SetupAnswer icon={<Minus size="md" />} title={copy.placeLater} selected={place.answer === "later"} onClick={place.later} />
      </SetupAnswers>
      {place.answer === "other" ? <PlacePicker flow={flow} /> : null}
      <Typo.Caption tone="secondary">{copy.placeNote}</Typo.Caption>
    </FirstRunStepCard>
  );
}

/** The city picker of Settings > Briefing. */
function PlacePicker({ flow }: { flow: FirstRunFlow }) {
  const { copy, style: { place } } = flow;
  const text = appCopy.settings.briefing;
  const found = useRef<Place[]>([]);
  const search = useCallback(async (query: string, signal: AbortSignal) => {
    found.current = await searchPlaces(query, signal);
    return placeOptions(found.current).slice(0, 7);
  }, []);
  const chosen = place.chosen;
  return (
    <SetupStageSheet>
      <Field>
        <FieldLabel htmlFor="first-run-place">{copy.placeLabel}</FieldLabel>
        <SearchableSelect id="first-run-place" align="start" label={copy.placeLabel} placeholder={copy.placeEmpty}
          value={chosen?.id ?? ""} options={chosen ? placeOptions([chosen]) : []} search={search}
          searchLabel={text.searchPlaces} searchPlaceholder={text.searchPlaces} searchClearLabel={appCopy.settings.options.timezoneSearchClear}
          allLabel={text.places} emptyLabel={text.emptyPlaces} idleEmptyLabel={text.searchPlaces}
          onChange={(id) => { const next = found.current.find((entry) => entry.id === id); if (next) place.pick(next); }} />
      </Field>
    </SetupStageSheet>
  );
}
