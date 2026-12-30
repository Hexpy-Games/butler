import { useEffect, useId, useMemo, useState } from "react";
import {
  FilteredSelectPopover,
  Popover,
  PopoverContent,
  PopoverTrigger,
  SelectButton,
  SettingsField,
} from "@/butler-ds";

export interface SettingsSearchableSelectOption {
  value: string;
  label: string;
  description?: string;
}

export function SettingsSearchableSelect({
  label,
  settingId,
  description,
  id,
  value,
  options,
  searchLabel,
  searchPlaceholder,
  searchClearLabel,
  allLabel,
  emptyLabel,
  onChange,
  disabled,
  search,
}: {
  label: string;
  settingId?: string;
  description?: string;
  id?: string;
  value: string;
  options: SettingsSearchableSelectOption[];
  searchLabel: string;
  searchPlaceholder: string;
  searchClearLabel: string;
  allLabel: string;
  emptyLabel: string;
  onChange: (value: string) => void;
  disabled?: boolean;
  search?: (query: string, signal: AbortSignal) => Promise<SettingsSearchableSelectOption[]>;
}) {
  const generatedId = useId();
  const controlId = id ?? generatedId;
  const descriptionId = useId();
  const [open, setOpen] = useState(false);
  const [searchValue, setSearchValue] = useState("");
  const [results, setResults] = useState<{ query: string; options: SettingsSearchableSelectOption[] }>();
  const query = searchValue.trim();
  useEffect(() => {
    if (!search || !open || disabled || !query) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      void search(query, controller.signal).then(options => {
        if (!controller.signal.aborted) setResults({ query, options });
      }).catch(() => {
        if (!controller.signal.aborted) setResults(undefined);
      });
    }, 250);
    return () => { clearTimeout(timer); controller.abort(); };
  }, [search, open, disabled, query]);
  const selectedOption = options.find((option) => option.value === value);
  const filteredOptions = useMemo(() => {
    if (search) return query && results?.query === query ? results.options : options;
    const match = query.toLowerCase();
    if (!match) return options;
    return options.filter((option) =>
      [option.label, option.value, option.description ?? ""].some((item) =>
        item.toLowerCase().includes(match),
      ),
    );
  }, [options, query, results, search]);

  return (
    <SettingsField
      settingId={settingId}
      data-test-class="settings-searchable-select-field"
      id={controlId}
      label={label}
      description={description}
      descriptionId={description ? descriptionId : undefined}
      control={
        <Popover open={open && !disabled} onOpenChange={(next) => {
          if (search && !next) { setSearchValue(""); setResults(undefined); }
          setOpen(next);
        }}>
          <PopoverTrigger asChild>
            <SelectButton
              disabled={disabled}
              id={controlId}
              aria-describedby={description ? descriptionId : undefined}
              data-test-class="settings-searchable-select-trigger"
            >
              {selectedOption?.label ?? value}
            </SelectButton>
          </PopoverTrigger>
          <PopoverContent
            align="end"
            data-menu-size="fit"
            sideOffset={6}
          >
            <FilteredSelectPopover
              title={label}
              searchLabel={searchLabel}
              searchPlaceholder={searchPlaceholder}
              searchClearLabel={searchClearLabel}
              searchValue={searchValue}
              filters={[{ id: "all", label: allLabel }]}
              activeFilterId="all"
              onFilterChange={() => undefined}
              onSearchChange={value => { setResults(undefined); setSearchValue(value); }}
              emptyLabel={emptyLabel}
              groups={[{
                id: "timezones",
                title: allLabel,
                items: filteredOptions.map((option) => ({
                  id: option.value,
                  label: option.label,
                  description: option.description,
                  selected: option.value === value,
                  onSelect: () => {
                    onChange(option.value);
                    if (search) { setSearchValue(""); setResults(undefined); }
                    setOpen(false);
                  },
                })),
              }]}
              width="fixed"
              resultsMaxRows={6.5}
            />
          </PopoverContent>
        </Popover>
      }
    />
  );
}
