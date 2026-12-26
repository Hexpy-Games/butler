import { appCopy } from "@/app/copy.ts";
import { useEffect, useRef, useState } from "react";
import { api } from "@/app/api.ts";
import { notifyError } from "@/app/notifications.ts";
import { useButlerStore } from "@/app/store.ts";
import type {
  AccessMode,
  ComposerModelState,
  ModelCatalogState,
  ModelCatalogView,
  ReasoningEffort,
  SettingsView as SettingsData,
} from "@/app/types.ts";
import { useSessionControlSnapshot } from "./useSessionControlSnapshot.ts";
import { runtimeModels } from "@/app/utils.ts";
import { resolveComposerModelTruth } from "../composerModelResolution.ts";
import { useComposerStore } from "../composerStore.ts";
import { isServerBackedSessionId } from "@/app/sessionIds.ts";
import { sessionFromNavigation } from "@/app/utils.ts";

export type ComposerControlPatch = {
  model?: string;
  reasoning_effort?: ReasoningEffort;
  access_mode?: AccessMode;
  plan_mode?: boolean;
};

export function useComposerControls(
  activeChatId: string,
  modelCatalog: ModelCatalogView,
  modelCatalogState: ModelCatalogState,
  settings: SettingsData,
) {
  const [model, setModel] = useState("");
  const modelRef = useRef(model);
  modelRef.current = model;
  const [modelState, setModelState] =
    useState<ComposerModelState>("loading");
  const [reasoning, setReasoning] = useState<ReasoningEffort>("medium");
  const [accessMode, setAccessMode] = useState(settings.access_mode);
  const [planMode, setPlanMode] = useState(Boolean(settings.plan_mode_default));
  const session = useSessionControlSnapshot(activeChatId);
  const remote = useOnOtherComputer(activeChatId);
  // A chat on another computer has plan mode only once its agent reports proposal support.
  const planModeAvailable = !remote || (session.snapshot?.session_id === activeChatId && session.snapshot.plan_proposals === true);
  useStoredPlanMode(activeChatId, session, setPlanMode);
  const composerSelectionTouchedRef = useRef(false);
  const refreshedGenerationRef = useRef<string | null>(null);
  const setGlobalModelCatalog = useButlerStore(
    (state) => state.setModelCatalog,
  );

  useEffect(() => {
    // A draft that just sent keeps its choice while its conversation is created.
    if (useButlerStore.getState().optimisticSessionStart?.id !== activeChatId) composerSelectionTouchedRef.current = false;
    refreshedGenerationRef.current = null;
  }, [activeChatId]);

  useEffect(() => {
    const truth = resolveComposerModelTruth({
      catalog: modelCatalog,
      catalogState: modelCatalogState,
      controls: session.snapshot,
      controlsState: session.loadState,
      settings,
      planModeAvailable,
    });
    setModelState(truth.state);
    if (truth.generationMismatch && session.snapshot) {
      const snapshotGeneration = session.snapshot.catalog_generation;
      const generationKey = `${snapshotGeneration}:${modelCatalog.generation}`;
      if (refreshedGenerationRef.current !== generationKey) {
        refreshedGenerationRef.current = generationKey;
        refreshCatalogGeneration(snapshotGeneration, activeChatId, setGlobalModelCatalog, session.reload);
      }
    }
    if (truth.state !== "ready") {
      setModel(truth.model);
      return;
    }
    if (!composerSelectionTouchedRef.current) {
      setModel(truth.model);
      setReasoning(truth.reasoning);
      setAccessMode(truth.accessMode);
      setPlanMode(truth.planMode);
    } else if (!runtimeModels(modelCatalog).some((item) => item.model_ref === modelRef.current)) {
      // A model chosen here and then deleted gives way to the resolved one.
      setModel(truth.model);
      setReasoning(truth.reasoning);
    }
  }, [
    activeChatId,
    modelCatalog,
    modelCatalogState,
    planModeAvailable,
    session.loadState,
    session.reload,
    session.snapshot,
    setGlobalModelCatalog,
    settings,
  ]);

  // What the agent runs when a message names no model; unknown after a failed controls read.
  const agentModel = session.loadState === "error" ? undefined : session.snapshot?.controls.model || settings.model;
  return {
    model,
    modelState,
    // Another computer's agent has its own models, which this catalog does not list.
    modelSubstituted: !remote && modelState === "ready" && model !== agentModel,
    setModel,
    reasoning,
    setReasoning,
    accessMode,
    setAccessMode,
    planMode: planModeAvailable && planMode,
    planModeAvailable,
    planModeBlocked: !planModeAvailable && session.snapshot?.session_id === activeChatId
      && session.snapshot.controls.plan_mode,
    setPlanMode,
    persistControls: session.persist,
    composerSelectionTouchedRef,
  };
}

/** A newer stored plan mode (an accepted proposal, another device) wins over a choice made here. */
function useStoredPlanMode(
  activeChatId: string,
  { saving, snapshot }: ReturnType<typeof useSessionControlSnapshot>,
  setPlanMode: (mode: boolean) => void,
): void {
  const appliedRef = useRef({ chatId: activeChatId, revision: -1 });
  useEffect(() => {
    if (appliedRef.current.chatId !== activeChatId) appliedRef.current = { chatId: activeChatId, revision: -1 };
    if (saving || snapshot?.session_id !== activeChatId || snapshot.revision <= appliedRef.current.revision) return;
    appliedRef.current.revision = snapshot.revision;
    setPlanMode(snapshot.controls.plan_mode);
  }, [activeChatId, saving, snapshot, setPlanMode]);
}

/** Whether the chat runs, or a draft will run, on another computer's agent. */
function useOnOtherComputer(activeChatId: string): boolean {
  const onOtherComputer = useButlerStore((state) =>
    Boolean(sessionFromNavigation(state.navigation, activeChatId)?.computer_id));
  const draftComputerId = useComposerStore((state) => state.computerId);
  return onOtherComputer || (!isServerBackedSessionId(activeChatId) && Boolean(draftComputerId));
}

/** Whichever side is older catches up; the picker stays usable meanwhile. */
function refreshCatalogGeneration(
  snapshotGeneration: string,
  activeChatId: string,
  setGlobalModelCatalog: (catalog: ModelCatalogView) => void,
  reloadControls: () => void,
) {
  void api<ModelCatalogView>("/model-catalog")
    .then((catalog) => {
      if (catalog.generation === snapshotGeneration) setGlobalModelCatalog(catalog);
      else reloadControls();
    })
    .catch((error) => {
      notifyError(error, appCopy.interfacePanels.modelRefreshFailed, {
        id: `model-catalog-generation-${activeChatId}`,
      });
    });
}
