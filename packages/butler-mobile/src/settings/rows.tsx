import { useEffect, useState } from "react";
import { View, useWindowDimensions } from "react-native";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { Icon, icons, ListGroup, ListRow, Sheet, Switch, Text, TextField, useTokens } from "@/ds";
import { useAppLocale, useMobileCopy } from "@/i18n";
import type { AccessMode, AppModelSummary, ReasoningEffort } from "./types";
import { effectiveReasoningEffort, reasoningOptionLabel } from "./useModelCatalog";
export { TimeRow } from "./TimeRow";

export function accessModeOptions(app: ReturnType<typeof getAppCopy>, factory: AccessMode) {
  return ([
    ["auto", "auto"], ["read_only", "readOnly"], ["ask_first", "askAlways"], ["ask_except_reads", "askFirst"], ["full_access", "fullAccess"],
  ] as const).map(([value, key]) => ({ value, label: app.permissions[key], description: app.permissions[`${key}Desc`],
    meta: [value === "auto" ? app.permissions.recommended : "", value === factory ? app.interfaceDetails.default : ""].filter(Boolean).join(" · ") }));
}

/** Picker rows: the chosen row shows an accent check and says "선택됨"; pickers never use the ListRow `selected` fill. */
export function usePicked() {
  const selected = getAppCopy(useAppLocale()).common.selected;
  return (on: boolean, label: (string | undefined)[]) => on
    ? { trailing: <Icon glyph={icons.CheckIcon} tone="accent" />, accessibilityLabel: [...label, selected].filter(Boolean).join(", ") }
    : {};
}

type SelectRowOption<T> = { value: T; label: string; description?: string; meta?: string; disabled?: boolean };

export function SelectRow<T extends string>({ title, description, value, options, onSelect, onReselect, disabled, search }: {
  title: string; description?: string; value: T;
  options: SelectRowOption<T>[];
  onSelect(value: T): void; onReselect?(): void; disabled?: boolean;
  search?: { label: string; empty: string; load?: (query: string, signal: AbortSignal) => Promise<SelectRowOption<T>[]> };
}) {
  const M = useMobileCopy();
  const t = useTokens();
  const { height } = useWindowDimensions();
  const picked = usePicked();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<{ query: string; options: SelectRowOption<T>[] }>();
  const load = search?.load;
  const term = query.trim();
  useEffect(() => {
    if (!load || !open || disabled || !term) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      void load(term, controller.signal).then(options => {
        if (!controller.signal.aborted) setResults({ query: term, options });
      }).catch(() => {
        if (!controller.signal.aborted) setResults(undefined);
      });
    }, 250);
    return () => { clearTimeout(timer); controller.abort(); };
  }, [disabled, load, open, term]);
  const visible = load ? (term && results?.query === term ? results.options : options)
    : search ? options.filter(o => o.label.toLowerCase().includes(query.toLowerCase())) : options;
  return <>
    <ListRow title={title} description={description} descriptionLines={description ? 3 : undefined}
      meta={options.find(o => o.value === value)?.label} disabled={disabled}
      onPress={() => { setResults(undefined); setQuery(""); setOpen(true); }} />
    <Sheet open={open && !disabled} onClose={() => setOpen(false)} title={title} cancelLabel={M.settings.cancel}>
      <View style={{ gap: t.length("--space-4"), minHeight: search ? height : undefined }}>
        {search ? <TextField label={search.label} value={query} onChangeText={value => { setResults(undefined); setQuery(value); }} /> : null}
        {visible.length ? <ListGroup>
          {visible.map(o => <ListRow key={o.value} title={o.label} description={o.description} meta={o.meta} disabled={o.disabled}
            {...picked(o.value === value, [o.label, o.description, o.meta])}
            onPress={() => { setOpen(false); if (o.value !== value) onSelect(o.value); else onReselect?.(); }} />)}
        </ListGroup> : null}
        {search && !visible.length ? <Text variant="caption">{search.empty}</Text> : null}
      </View>
    </Sheet>
  </>;
}

export function SwitchRow({ title, value, onChange, disabled }: {
  title: string; value: boolean; onChange(value: boolean): void; disabled?: boolean;
}) {
  return <ListRow title={title} trailing={<Switch value={value} label={title} onValueChange={onChange} disabled={disabled} />} />;
}

export function ReasoningRow({ title, model, value, onSelect }: {
  title: string; model: AppModelSummary | undefined; value: ReasoningEffort; onSelect(value: ReasoningEffort): void;
}) {
  const locale = useAppLocale();
  const efforts = model?.reasoning_efforts ?? ["none"];
  return <SelectRow title={title} value={effectiveReasoningEffort(model, value)} onSelect={onSelect}
    options={efforts.map(e => ({ value: e, label: reasoningOptionLabel(model, e, locale) }))}
    disabled={efforts.length <= 1} />;
}
