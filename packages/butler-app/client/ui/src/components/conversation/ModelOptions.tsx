import type { ReactNode } from "react";
import { useMemo, useState } from "react";
import {
  ADAPTIVE_MEDIA,
  FilteredSelectPopover,
  type FilteredSelectFooterOption,
  useMediaMatch,
} from "@/butler-ds";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { AppModelSummary } from "@/app/types.ts";
import { modelDisplayName, tokenWindowLabel } from "@/app/utils.ts";

interface ModelSourceGroup {
  id: string;
  label: string;
  models: AppModelSummary[];
}

function buildModelSources(
  models: readonly AppModelSummary[],
  mySubscriptionsLabel: string,
): ModelSourceGroup[] {
  const regular: AppModelSummary[] = [];
  const external: AppModelSummary[] = [];
  for (const item of models) {
    (item.external_cli ? external : regular).push(item);
  }
  const byProvider = new Map<string, ModelSourceGroup>();
  for (const item of regular) {
    const existing = byProvider.get(item.provider_id);
    if (existing) {
      existing.models.push(item);
    } else {
      byProvider.set(item.provider_id, {
        id: item.provider_id,
        label: item.provider_label,
        models: [item],
      });
    }
  }
  const list = [...byProvider.values()];
  if (external.length > 0) {
    list.push({ id: "my-subscriptions", label: mySubscriptionsLabel, models: external });
  }
  return list;
}

/**
 * The composer's model choices with search and provider filters. `footer`
 * adds reasoning choices below the list. `filter` lets a caller
 * keep the search and provider filter across reopening; without it they reset.
 */
export function ModelOptions({
  models,
  value,
  onSelect,
  footer,
  filter,
}: {
  models: readonly AppModelSummary[];
  value: string;
  onSelect: (model: AppModelSummary) => void;
  footer?: { title: ReactNode; options: FilteredSelectFooterOption[] };
  filter?: ModelOptionsFilter;
}) {
  useAppLocale();
  const local = useModelOptionsFilter();
  const { searchValue, setSearchValue, providerFilter, setProviderFilter } = filter ?? local;
  const mySubscriptionsLabel = appCopy.composer.mySubscriptions;
  const subscriptionLimitedLabel = appCopy.composer.subscriptionLimited;
  const compact = useMediaMatch(ADAPTIVE_MEDIA.compact);

  const sources = useMemo(
    () => buildModelSources(models, mySubscriptionsLabel),
    [models, mySubscriptionsLabel],
  );

  const modelGroups = useMemo(() => {
    const query = searchValue.trim().toLowerCase();
    return sources.map((source) => {
      const items = (providerFilter === "all" || source.id === providerFilter ? source.models : [])
        .filter((item) => {
          if (!query) return true;
          return [
            modelDisplayName(item),
            item.model_id,
            item.provider_label,
          ].some((field) => field.toLowerCase().includes(query));
        })
        .map((item) => ({
          id: item.model_ref,
          label: modelDisplayName(item),
          description: tokenWindowLabel(item.context_window_tokens),
          tooltipLabel: item.external_cli && !compact ? subscriptionLimitedLabel : undefined,
          selected: item.model_ref === value,
          onSelect: () => onSelect(item),
        }));
      return {
        id: source.id,
        title: source.label,
        items,
      };
    });
  }, [compact, onSelect, providerFilter, searchValue, sources, subscriptionLimitedLabel, value]);

  return (
    <FilteredSelectPopover
      title={appCopy.composer.model}
      searchLabel={appCopy.composer.model}
      searchPlaceholder={appCopy.composer.modelSearch}
      searchClearLabel={appCopy.composer.modelSearchClear}
      searchValue={searchValue}
      filters={[
        { id: "all", label: appCopy.composer.allProviders },
        ...sources.map(({ id, label }) => ({ id, label })),
      ]}
      activeFilterId={providerFilter}
      onFilterChange={setProviderFilter}
      onSearchChange={setSearchValue}
      emptyLabel={appCopy.composer.noModels}
      groups={modelGroups}
      footerTitle={footer?.title}
      footerOptions={footer?.options}
    />
  );
}

export interface ModelOptionsFilter {
  searchValue: string;
  setSearchValue: (value: string) => void;
  providerFilter: string;
  setProviderFilter: (id: string) => void;
}

/** The search text and provider filter of a model list. */
export function useModelOptionsFilter(): ModelOptionsFilter {
  const [searchValue, setSearchValue] = useState("");
  const [providerFilter, setProviderFilter] = useState("all");
  return { searchValue, setSearchValue, providerFilter, setProviderFilter };
}
