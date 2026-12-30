import { useCallback, useState } from "react";
import { api } from "@/app/api.ts";
import { EMPTY_SETTINGS } from "@/app/constants.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { notifyStatus } from "@/app/notifications.ts";
import { useButlerStore } from "@/app/store.ts";
import type { SettingsView } from "@/app/types.ts";
import { Button, IconButton, Inline, Plus, SettingsField, SettingsSection, Stack, TimePicker, Tooltip, Trash2 } from "@/butler-ds";
import { useSettingsUIStore } from "@/stores/settingsUIStore.ts";
import { ProactiveFields } from "./ProactiveFields";
import { SettingsSearchableSelect } from "./SettingsSearchableSelect";
import { SettingsSwitch } from "./SettingsSwitch";

export function briefingSections() {
  const copy = appCopy.settings.briefing;
  return <>
    <SettingsSection id="briefing" kind="form" title={copy.title} description={copy.description}><BriefingFields /></SettingsSection>
    <SettingsSection id="proactive" kind="form" title={copy.proactiveTitle}><ProactiveFields /></SettingsSection>
  </>;
}

function BriefingFields() {
  const locale = useAppLocale();
  const copy = appCopy.settings.briefing;
  const draft = useSettingsUIStore(state => state.draft);
  const saving = useSettingsUIStore(state => state.saving);
  const update = useSettingsUIStore(state => state.update);
  const setSettings = useButlerStore(state => state.setSettings);
  const times = draft?.briefing_times ?? EMPTY_SETTINGS.briefing_times;
  const enabled = draft?.briefing_enabled ?? EMPTY_SETTINGS.briefing_enabled;
  const place = draft?.briefing_place;
  const disabled = !enabled || saving || !draft;
  const atLimit = times.length >= 10;
  const clear = { value: "", label: copy.noPlace };
  const search = useCallback(async (query: string, signal: AbortSignal) => {
    const { places } = await api<{ places: NonNullable<SettingsView["briefing_place"]>[] }>(
      `/places?q=${encodeURIComponent(query)}`, { signal },
    );
    return [{ value: "", label: copy.noPlace }, ...places.slice(0, 7).map(place => {
      const ambiguous = places.some(other => other.id !== place.id && other.name === place.name && other.country === place.country);
      return { value: place.id, label: [place.name, ambiguous && place.region !== place.name && place.region, place.country].filter(Boolean).join(", ") };
    })];
  }, [copy.noPlace]);
  const saveTimes = (next: string[]) => { void update({ briefing_times: next.sort() }, setSettings); };
  const addTime = () => {
    const [hour, minute] = times.at(-1)!.split(":").map(Number);
    let nextHour = (hour + 3) % 24;
    let next = `${String(nextHour).padStart(2, "0")}:${String(minute).padStart(2, "0")}`;
    while (times.includes(next)) {
      nextHour = (nextHour + 1) % 24;
      next = `${String(nextHour).padStart(2, "0")}:00`;
    }
    saveTimes([...times, next]);
  };

  return <>
    <SettingsSwitch settingId="briefing" label={copy.enabled} checked={enabled} disabled={saving}
      onChange={briefing_enabled => { void update({ briefing_enabled }, setSettings); }} />
    <SettingsField settingId="briefing-times" label={copy.times} control={<Stack gap="sm">
      {times.map(time => <BriefingTime key={time} time={time} locale={locale} disabled={disabled}
        onRemove={times.length > 1 ? () => saveTimes(times.filter(value => value !== time)) : undefined}
        onSave={value => {
          if (times.includes(value)) notifyStatus(copy.duplicateTime, { id: "briefing-time", tone: "error" });
          else saveTimes(times.map(item => item === time ? value : item));
        }} />)}
      <Stack.Item><Tooltip label={atLimit ? copy.timeLimit : undefined} side="right">
        <Button variant="outline" size="sm" disabled={disabled} aria-disabled={atLimit || undefined}
          iconStart={<Plus size="sm" />} onClick={addTime}>{copy.addTime}</Button>
      </Tooltip></Stack.Item>
    </Stack>} />
    <SettingsSearchableSelect settingId="briefing-place" label={copy.place} description={copy.placeDescription}
      value={place?.id ?? ""} disabled={disabled} search={search}
      onChange={value => { if (value !== (place?.id ?? "")) void update({ briefing_place: value || null }, setSettings); }}
      searchLabel={copy.searchPlaces} searchPlaceholder={copy.searchPlaces} searchClearLabel={appCopy.settings.options.timezoneSearchClear}
      allLabel={copy.places} emptyLabel={copy.emptyPlaces}
      options={place ? [clear, { value: place.id, label: [place.name, place.country].join(", ") }] : [clear]} />
  </>;
}

function BriefingTime({ time, locale, disabled, onSave, onRemove }: {
  time: string; locale: string; disabled: boolean; onSave(value: string): void; onRemove?: () => void;
}) {
  const [draft, setDraft] = useState(time);
  const copy = appCopy.settings;
  return <Inline gap="xs" wrap={false} onBlur={event => {
    const row = event.currentTarget;
    const popupId = row.querySelector('[aria-haspopup="dialog"]')?.getAttribute("aria-controls");
    const next = event.relatedTarget;
    if (next && (row.contains(next) || (popupId && document.getElementById(popupId)?.contains(next)))) return;
    if (!next && row.querySelector('[data-slot="time-picker"][data-open]')) return;
    if (draft === time) return;
    setDraft(time);
    if (!disabled) onSave(draft);
  }}>
    <TimePicker value={draft} locale={locale} disabled={disabled} aria-label={copy.briefing.times}
      pickerLabel={copy.memory.pickTime} onValueChange={setDraft} />
    {onRemove && <IconButton label={copy.briefing.removeTime} disabled={disabled} onClick={onRemove}><Trash2 size="md" /></IconButton>}
  </Inline>;
}
