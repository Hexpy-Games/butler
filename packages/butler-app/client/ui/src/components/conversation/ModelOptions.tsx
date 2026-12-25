import type { ReactNode } from "react";
import { useMemo } from "react";
import {
  ADAPTIVE_MEDIA,
  FilteredSelectPopover,
  type FilteredSelectFooterOption,
  useMediaMatch,
} from "@/butler-ds";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import type { AppModelSummary } from "@/app/types.ts";
import {
  externalTokenWindowLabel,
  modelDisplayName,
  tokenWindowLabel,
} from "@/app/utils.ts";
import { useComposerStore } from "./composerStore";
import {
  buildModelSources,
  hasReadyExternalModel,
  useModelOptionsFilter,
  type ModelOptionsFilter,
} from "./modelOptionsHelpers";

export { useModelOptionsFilter, type ModelOptionsFilter };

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
  const connectExternalLabel = appCopy.composer.connectExternal;
  const compact = useMediaMatch(ADAPTIVE_MEDIA.compact);
  const modelCatalog = useButlerStore((store) => store.modelCatalog);
  const openSettings = useButlerStore((store) => store.openSettings);
  const setModelMenuOpen = useComposerStore((store) => store.setModelMenuOpen);

  const hasReadyExternal = useMemo(
    () => hasReadyExternalModel(modelCatalog, models),
    [modelCatalog, models],
  );

  const sources = useMemo(
    () => buildModelSources(models, mySubscriptionsLabel),
    [models, mySubscriptionsLabel],
  );

  const modelGroups = useMemo(() => {
    const query = searchValue.trim().toLowerCase();
    return sources
      .filter((source) => providerFilter === "all" || source.id === providerFilter)
      .flatMap((source) => source.groups)
      .map((group) => {
        const items = group.models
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
            description: item.external_cli
              ? externalTokenWindowLabel(item.context_window_tokens)
              : tokenWindowLabel(item.context_window_tokens),
            tooltipLabel: item.external_cli && !compact ? subscriptionLimitedLabel : undefined,
            selected: item.model_ref === value,
            onSelect: () => onSelect(item),
          }));
        return {
          id: group.id,
          title: group.label,
          items,
        };
      });
  }, [compact, onSelect, providerFilter, searchValue, sources, subscriptionLimitedLabel, value]);

  const groups = useMemo(() => {
    if (hasReadyExternal || searchValue.trim() || providerFilter !== "all") return modelGroups;
    return [
      ...modelGroups,
      {
        id: "connect-external",
        title: mySubscriptionsLabel,
        items: [{
          id: "connect-external",
          label: connectExternalLabel,
          onSelect: () => {
            setModelMenuOpen(false);
            void openSettings("models");
          },
        }],
      },
    ];
  }, [connectExternalLabel, hasReadyExternal, modelGroups, mySubscriptionsLabel, openSettings, providerFilter, searchValue, setModelMenuOpen]);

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
      groups={groups}
      footerTitle={footer?.title}
      footerOptions={footer?.options}
    />
  );
}
