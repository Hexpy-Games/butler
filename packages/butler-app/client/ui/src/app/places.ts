import { api } from "./api.ts";
import type { SettingsView } from "./types.ts";

/** A city of the morning briefing, as the agent names it. */
export type Place = NonNullable<SettingsView["briefing_place"]>;

export async function searchPlaces(query: string, signal: AbortSignal): Promise<Place[]> {
  return (await api<{ places: Place[] }>(`/places?q=${encodeURIComponent(query)}`, { signal })).places;
}

/** The city this computer's time zone is named after, or null. */
export async function suggestedPlace(): Promise<Place | null> {
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const { places } = await api<{ places: Place[] }>(`/places?zone=${encodeURIComponent(zone)}`);
  return places[0] ?? null;
}

/** Picker rows; the region tells apart two cities of the same name and country. */
export function placeOptions(places: Place[]): Array<{ value: string; label: string }> {
  return places.map((place) => {
    const ambiguous = places.some((other) => other.id !== place.id && other.name === place.name && other.country === place.country);
    return { value: place.id, label: [place.name, ambiguous && place.region !== place.name && place.region, place.country].filter(Boolean).join(", ") };
  });
}
