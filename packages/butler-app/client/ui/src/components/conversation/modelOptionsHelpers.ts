import { useState } from "react";
import type { AppModelSummary, ModelCatalogView } from "@/app/types.ts";

export interface ModelSourceGroup {
  id: string;
  label: string;
  models: AppModelSummary[];
}

export function buildModelSources(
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

export function hasReadyExternalModel(
  modelCatalog: ModelCatalogView,
  models: readonly AppModelSummary[],
): boolean {
  const catalogModels = [
    ...(modelCatalog.registered_models ?? []),
    ...(modelCatalog.models ?? []),
  ];
  return (
    models.some((item) => item.external_cli && item.availability === "ready") ||
    catalogModels.some((item) => item.external_cli && item.availability === "ready")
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
