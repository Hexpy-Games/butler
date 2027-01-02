import { useEffect, useMemo, useState } from "react";
import { FilteredSelectPopover, Popover, PopoverContent, PopoverTrigger, SelectButton } from "@/butler-ds";

export interface SearchableSelectOption {
  value: string;
  label: string;
  description?: string;
}

export interface SearchableSelectProps {
  label: string;
  value: string;
  options: SearchableSelectOption[];
  searchLabel: string;
  searchPlaceholder: string;
  searchClearLabel: string;
  allLabel: string;
  emptyLabel: string;
  /** Said by an empty list before anything is typed. */
  idleEmptyLabel?: string;
  /** Shown on the button while nothing is chosen. */
  placeholder?: string;
  align?: "start" | "end";
  onChange: (value: string) => void;
  disabled?: boolean;
  search?: (query: string, signal: AbortSignal) => Promise<SearchableSelectOption[]>;
  id: string;
  describedBy?: string;
  testClass?: string;
}

/** A button opening a searchable list: local options, or results looked up as the user types. */
export function SearchableSelect({
  label, value, options, searchLabel, searchPlaceholder, searchClearLabel, allLabel, emptyLabel, idleEmptyLabel,
  placeholder, align = "end", onChange, disabled, search, id, describedBy, testClass,
}: SearchableSelectProps) {
  const [open, setOpen] = useState(false);
  const [searchValue, setSearchValue] = useState("");
  const [results, setResults] = useState<{ query: string; options: SearchableSelectOption[] }>();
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
    <Popover open={open && !disabled} onOpenChange={(next) => {
      if (search && !next) { setSearchValue(""); setResults(undefined); }
      setOpen(next);
    }}>
      <PopoverTrigger asChild>
        <SelectButton disabled={disabled} id={id} aria-describedby={describedBy} data-test-class={testClass}>
          {selectedOption?.label ?? (value || placeholder)}
        </SelectButton>
      </PopoverTrigger>
      <PopoverContent align={align} data-menu-size="fit" sideOffset={6}>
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
          emptyLabel={query ? emptyLabel : idleEmptyLabel ?? emptyLabel}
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
  );
}
