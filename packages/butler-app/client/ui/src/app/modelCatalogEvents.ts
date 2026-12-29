import { api } from "@/app/api";
import { useButlerStore } from "@/app/store";
import type { ModelCatalogView, TimelineEvent } from "@/app/types";
import { predatesSettingsSnapshot } from "@/hooks/live-session/liveSettingsSync.ts";

export function receiveModelCatalogEvent(event: TimelineEvent): void {
  if (event.type !== "model_catalog.updated" || predatesSettingsSnapshot(event)) return;
  reloadModelCatalog();
}

export function reloadModelCatalog(): void {
  void api<ModelCatalogView>("/model-catalog")
    .then(catalog => useButlerStore.getState().setModelCatalog(catalog))
    .catch(() => {});
}
