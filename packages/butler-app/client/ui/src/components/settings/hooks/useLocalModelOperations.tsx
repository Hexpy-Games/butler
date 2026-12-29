import { useState } from "react";
import { apiErrorCode } from "@/app/api";
import { settingsErrorCopy } from "@/app/settingsErrors";
import { appCopy } from "@/app/copy.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
import { modelDisplayName } from "@/app/utils.ts";
import {
  localModelPayload,
  responseTimeoutMs,
  discoverLocalModels,
  registerLocalModel,
  deleteLocalModel,
} from "../localModelApi";
import type {
  AppModelSummary,
  LocalModelDiscoveryRequest,
  LocalModelDiscoveryResult,
  ModelCatalogView,
} from "@/app/types.ts";

interface UseLocalModelOperationsProps {
  platform: LocalModelDiscoveryRequest["platform"];
  serverUrl: string;
  apiKey: string | undefined;
  manualModelId: string;
  manualDisplayName: string;
  manualContext: string;
  /** The response time limit field, in seconds. */
  responseTimeout: string;
  preservedReasoningBudgetRatio?: number;
  /** Sent only when the user changed the image input switch. */
  imageInput?: boolean;
  editingModelRef: string;
  selectedModel: AppModelSummary | null;
  canDiscover: boolean;
  canRegister: boolean;
  isEditing: boolean;
  busy: "discover" | "register" | "delete" | null;
  setDiscovery: (value: LocalModelDiscoveryResult | null) => void;
  setSelectedModelRef: (value: string) => void;
  setManualModelId: (value: string) => void;
  setManualDisplayName: (value: string) => void;
  setManualContext: (value: string) => void;
  seedImageInput: (model: AppModelSummary | null) => void;
  setBusy: (value: "discover" | "register" | "delete" | null) => void;
  setStatus: (value: string) => void;
  onCatalogChange: (catalog: ModelCatalogView) => void;
  onSaved?: () => void;
}

export function useLocalModelOperations({
  platform,
  serverUrl,
  apiKey,
  manualModelId,
  manualDisplayName,
  manualContext,
  responseTimeout,
  preservedReasoningBudgetRatio,
  imageInput,
  editingModelRef,
  selectedModel,
  canDiscover,
  canRegister,
  isEditing,
  busy,
  setDiscovery,
  setSelectedModelRef,
  setManualModelId,
  setManualDisplayName,
  setManualContext,
  seedImageInput,
  setBusy,
  setStatus,
  onCatalogChange,
  onSaved,
}: UseLocalModelOperationsProps) {
  const [discoveryError, setDiscoveryError] = useState<string>();
  const copy = appCopy.settings.localModels;

  async function discover() {
    if (!canDiscover) return;
    setDiscoveryError(undefined);
    setBusy("discover");
    setStatus("");
    setDiscovery(null);
    try {
      const result = await discoverLocalModels(platform, serverUrl, apiKey, editingModelRef);
      setDiscovery(result);
      const foundModel = result.models.find((model) => model.model_id === manualModelId) ?? result.models[0];
      setSelectedModelRef(foundModel?.model_ref ?? "");
      setManualModelId(foundModel?.model_id ?? manualModelId);
      setManualDisplayName(foundModel?.display_name ?? manualDisplayName);
      setManualContext(
        foundModel
          ? String(
              foundModel.context_window_tokens ??
                (foundModel.model_id === manualModelId ? manualContext : ""),
            )
          : manualContext,
      );
      seedImageInput(foundModel ?? null);
      setStatus(copy.discoveredStatus(result.models.length));
    } catch (error) {
      setDiscoveryError(apiErrorCode(error) ?? "local_model_discovery_failed");
    } finally {
      setBusy(null);
    }
  }

  async function register() {
    if (!canRegister) return;
    setBusy("register");
    setStatus("");
    const sourceModel = selectedModel;
    const payload = localModelPayload(
      sourceModel,
      platform,
      serverUrl,
      manualModelId,
      manualDisplayName,
      manualContext,
      preservedReasoningBudgetRatio,
      apiKey,
      imageInput,
      responseTimeoutMs(responseTimeout),
    );
    try {
      const result = await registerLocalModel(isEditing, editingModelRef, payload);
      onCatalogChange(result.catalog);
      notifyStatus(
        isEditing
          ? copy.savedStatus(modelDisplayName(result.model))
          : copy.registeredStatus(modelDisplayName(result.model)),
        {
          id: isEditing ? "local-model-update" : "local-model-registration",
          tone: "ok",
        },
      );
      onSaved?.();
    } catch (error) {
      notifyError(error, appCopy.settings.localModelErrors.register, {
        id: isEditing ? "local-model-update" : "local-model-registration",
      });
    } finally {
      setBusy(null);
    }
  }

  async function deleteModel(model: AppModelSummary) {
    if (busy) return;
    setBusy("delete");
    setStatus("");
    try {
      const result = await deleteLocalModel(model);
      onCatalogChange(result.catalog);
      notifyStatus(copy.deletedStatus(modelDisplayName(model)), {
        id: "local-model-delete",
        tone: "ok",
      });
    } catch (error) {
      if (!(error instanceof Error) || error.message !== "Deletion cancelled") {
        notifyError(error, copy.errors.delete, { id: "local-model-delete" });
      }
    } finally {
      setBusy(null);
    }
  }

  return {
    discoveryError: discoveryError ? settingsErrorCopy({ code: discoveryError }, appCopy.settings.localModelErrors.discover) : undefined,
    clearDiscoveryError: () => setDiscoveryError(undefined),
    discover,
    register,
    deleteModel,
  };
}
