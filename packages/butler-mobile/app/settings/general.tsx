import { useCallback, useState } from "react";
import { icons, ListGroup, ListRow, showToast } from "@/ds";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { useAppLocale } from "@/i18n";
import { SettingsScreen, LoadState } from "@/settings/layout";
import { accessModeOptions, SelectRow, SwitchRow, TimeRow } from "@/settings/rows";
import { useConversation } from "@/conversation/live";
import type { SettingsView } from "@/settings/types";
import { useSettings } from "@/settings/useSettings";

export default function GeneralSettings() {
  const app = getAppCopy(useAppLocale());
  const S = app.settings;
  const { settings, error, reload, update } = useSettings();
  return <SettingsScreen title={S.sections.general} automaticallyAdjustKeyboardInsets={false}>
    {!settings ? <ListGroup><LoadState error={error} onRetry={reload} /></ListGroup> : <>
      <ListGroup label={S.pageSections.languageRegion}>
        <SelectRow title={S.fields.timezone} value={settings.timezone.trim() || "UTC"}
          options={timezoneOptions()} search={{ label: S.options.timezoneSearch, empty: S.options.timezoneEmpty }} onSelect={timezone => { void update({ timezone }); }} />
      </ListGroup>
      <ListGroup label={S.pageSections.conversationInput}>
        <SelectRow title={S.fields.followUpBehavior} value={settings.follow_up_behavior} options={[
          { value: "queue", label: S.options.queueWhileBusy }, { value: "steer", label: S.options.steerCurrentTurn },
        ]} onSelect={follow_up_behavior => { void update({ follow_up_behavior }); }} />
        <SwitchRow title={S.fields.planModeDefault} value={settings.plan_mode_default} onChange={plan_mode_default => { void update({ plan_mode_default }); }} />
      </ListGroup>
      <ListGroup label={S.pageSections.sidebar}>
        <SwitchRow title={app.interfaceDetails.smartGroups}
          value={settings.smart_grouping_enabled} onChange={smart_grouping_enabled => { void update({ smart_grouping_enabled }); }} />
      </ListGroup>
      <ListGroup label={S.pageSections.defaultPermission}>
        <SelectRow title={S.fields.chatAccess} value={settings.access_mode}
          options={accessModeOptions(app, "ask_except_reads")} onSelect={access_mode => { void update({ access_mode }); }} />
        <SelectRow title={S.fields.scheduleAccess} value={settings.schedule_access_mode ?? "auto"}
          options={accessModeOptions(app, "auto")} onSelect={schedule_access_mode => { void update({ schedule_access_mode }); }} />
      </ListGroup>
      <ListGroup>
        <SelectRow title={S.fields.searchProvider} value={settings.web_search.provider} options={[
          { value: "duckduckgo-html", label: S.options.searchProviderDuckDuckGo }, { value: "auto", label: S.options.searchProviderAuto },
          { value: "brave", label: S.options.searchProviderBrave }, { value: "tavily", label: S.options.searchProviderTavily },
          { value: "openai-web-search", label: S.options.searchProviderOpenAi }, { value: "chatgpt-plan-web-search", label: S.options.searchProviderChatGpt },
          { value: "disabled", label: S.options.searchProviderDisabled },
        ]} onSelect={provider => { void update({ web_search: { provider } }); }} />
      </ListGroup>
      <BriefingGroup settings={settings} update={update} />
      <ProactiveGroup settings={settings} update={update} />
    </>}
  </SettingsScreen>;
}

function timezoneOptions(): Array<{ value: string; label: string }> {
  const fallback = ["UTC", "Asia/Seoul", "America/Los_Angeles", "America/New_York", "Europe/London", "Europe/Paris"];
  const timezones = typeof Intl.supportedValuesOf === "function" ? Intl.supportedValuesOf("timeZone") : fallback;
  return [...new Set(["UTC", ...timezones])].map(timezone => ({ value: timezone, label: timezone.replace(/_/gu, " ") }));
}

function BriefingGroup({ settings, update }: { settings: SettingsView; update: ReturnType<typeof useSettings>["update"] }) {
  const copy = getAppCopy(useAppLocale()).settings.briefing;
  const { client } = useConversation();
  const [saving, setSaving] = useState(false);
  const { briefing_times: times, briefing_enabled: enabled = true, briefing_place: place } = settings;
  const load = useCallback(async (query: string, signal: AbortSignal) => {
    const result = await client?.request<{ places: NonNullable<SettingsView["briefing_place"]>[] }>(
      `/places?q=${encodeURIComponent(query)}`, { signal },
    );
    const places = result?.places ?? [];
    return [{ value: "", label: copy.noPlace }, ...places.slice(0, 7).map(place => {
      const ambiguous = places.some(other => other.id !== place.id && other.name === place.name && other.country === place.country);
      return { value: place.id, label: [place.name, ambiguous && place.region !== place.name && place.region, place.country].filter(Boolean).join(", ") };
    })];
  }, [client, copy.noPlace]);
  if (times === undefined) return null;
  const disabled = saving || !enabled;
  const atLimit = times.length >= 10;
  const clear = { value: "", label: copy.noPlace };
  const save = async (patch: Parameters<typeof update>[0]) => {
    setSaving(true);
    try { await update(patch); } finally { setSaving(false); }
  };
  const saveTimes = (next: string[]) => { void save({ briefing_times: next.sort() }); };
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
  return <ListGroup label={copy.title} footer={copy.description}>
    <SwitchRow title={copy.enabled} value={enabled} disabled={saving} onChange={briefing_enabled => { void save({ briefing_enabled }); }} />
    {times.map(time => <TimeRow key={time} title={copy.times} value={time} disabled={disabled}
      remove={times.length > 1 ? { label: copy.removeTime, onPress: () => saveTimes(times.filter(value => value !== time)) } : undefined}
      onChange={value => {
        if (value === time) return;
        if (times.includes(value)) showToast({ message: copy.duplicateTime, tone: "error" });
        else saveTimes(times.map(item => item === time ? value : item));
      }} />)}
    <ListRow title={copy.addTime} description={atLimit ? copy.timeLimit : undefined} icon={icons.Plus}
      disabled={disabled || atLimit} onPress={addTime} />
    <SelectRow title={copy.place} description={copy.placeDescription} value={place?.id ?? ""} disabled={disabled}
      search={{ label: copy.searchPlaces, empty: copy.emptyPlaces, load }}
      options={place ? [clear, { value: place.id, label: [place.name, place.country].join(", ") }] : [clear]}
      onSelect={value => { void save({ briefing_place: value || null }); }} />
  </ListGroup>;
}

function ProactiveGroup({ settings, update }: { settings: SettingsView; update: ReturnType<typeof useSettings>["update"] }) {
  const S = getAppCopy(useAppLocale()).settings;
  return <>
    <ListGroup label={S.briefing.proactiveTitle}>
      <SelectRow title={S.memory.proactiveLevel} value={settings.proactive_level ?? "sometimes"}
        options={[{ value: "off", label: S.memory.proactiveOff }, { value: "sometimes", label: S.memory.proactiveSometimes }, { value: "often", label: S.memory.proactiveOften }]}
        onSelect={proactive_level => void update({ proactive_level })} />
      <SwitchRow title={S.memory.researchAhead} value={settings.proactive_research_enabled ?? true} disabled={settings.proactive_level === "off"}
        onChange={proactive_research_enabled => void update({ proactive_research_enabled })} />
      <SwitchRow title={S.memory.researchBrowser} value={settings.proactive_research_browser ?? true}
        disabled={settings.proactive_level === "off" || settings.proactive_research_enabled === false}
        onChange={proactive_research_browser => void update({ proactive_research_browser })} />
    </ListGroup>
    <ListGroup label={S.memory.quietHours} footer={S.memory.quietHoursDescription}>
      <TimeRow title={S.memory.quietHoursStart} value={settings.quiet_hours_start ?? "22:00"}
        onChange={quiet_hours_start => void update({ quiet_hours_start })} />
      <TimeRow title={S.memory.quietHoursEnd} value={settings.quiet_hours_end ?? "07:00"} onChange={quiet_hours_end => void update({ quiet_hours_end })} />
    </ListGroup>
  </>;
}
