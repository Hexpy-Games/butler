import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import type { ModelCatalog, ReasoningEffort, SessionControls, SessionControlsView } from "../../../butler-protocol/src/index.ts";
import type { GatewayClient } from "../../../butler-protocol/src/client/index.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { showToast } from "@/ds";
import { useAppLocale, useMobileCopy } from "@/i18n";
import { useSettings } from "@/settings/useSettings";
import { draftControls, type DraftControls } from "./draftControls";
import { useConversation } from "./live";

const catalogs = new WeakMap<GatewayClient, Promise<ModelCatalog>>();

function requestControls(client: GatewayClient, sessionId: string) {
  return client.request<SessionControlsView>(`/sessions/${encodeURIComponent(sessionId)}/controls`);
}

function useControlUpdates(sessionId: string | undefined, newChat: boolean, receive: (next: SessionControlsView) => void, onSupport: Dispatch<SetStateAction<boolean | null | undefined>>, lookup: number) {
  const { client, reconcile, subscribe } = useConversation();
  const appCopy = getAppCopy(useAppLocale());
  // A new chat has no controls yet; the general chat's say whether this agent supports plan proposals.
  // `reconcile` is a dependency because events lost in a stream gap may have changed the controls.
  useEffect(() => {
    const source = sessionId ?? (newChat ? "general" : undefined);
    if (!client || !source) return;
    let closed = false;
    requestControls(client, source).then(next => {
      if (closed) return;
      onSupport(next.plan_proposals === true);
      if (sessionId) receive(next);
    }).catch(() => {
      if (closed) return;
      onSupport(known => known ?? null);
      if (sessionId) showToast({ message: appCopy.interfacePanels.controlsFailed, tone: "error" });
    });
    return () => { closed = true; };
  }, [client, sessionId, newChat, reconcile, appCopy, receive, onSupport, lookup]);
  useEffect(() => subscribe(event => {
    if (event.type !== "session.controls_updated" || !sessionId || event.payload?.session_id !== sessionId) return;
    const { session_id, revision, catalog_generation, ...controls } = event.payload as unknown as SessionControls & Omit<SessionControlsView, "controls">;
    receive({ session_id, revision, catalog_generation, controls });
  }), [sessionId, subscribe, receive]);
}

function useCatalogRefresh(view: SessionControlsView | null, catalog: ModelCatalog | null, setCatalog: (catalog: ModelCatalog) => void) {
  const { client } = useConversation();
  const copy = useMobileCopy();
  useEffect(() => {
    if (!client || !view || !catalog || view.catalog_generation === catalog.generation) return;
    let closed = false;
    const request = client.request<ModelCatalog>("/model-catalog");
    catalogs.set(client, request);
    void request.then(next => { if (!closed) setCatalog(next); })
      .catch(() => { if (!closed) showToast({ message: copy.chat.modelFailed, tone: "error" }); });
    return () => { closed = true; };
  }, [client, view?.catalog_generation, catalog?.generation, copy]);
}

export function useControls(sessionId: string | undefined, newChat = false) {
  const { client } = useConversation();
  const copy = useMobileCopy();
  const appCopy = getAppCopy(useAppLocale());
  const { settings } = useSettings();
  const [draft, setDraft] = useState<DraftControls | null>(null);
  const [catalog, setCatalog] = useState<ModelCatalog | null>(null);
  const [view, setView] = useState<SessionControlsView | null>(null);
  // undefined: not known yet; null: the lookup failed.
  const [planSupported, setPlanSupported] = useState<boolean | null | undefined>(undefined);
  const [lookup, setLookup] = useState(0);
  const [planChoice, setPlanChoice] = useState<boolean | null>(null);
  const planSaving = useRef(0);
  const latest = useRef<SessionControlsView | null>(null);
  const receive = useCallback((next: SessionControlsView) => {
    if (latest.current && next.revision < latest.current.revision) return;
    // A mode changed elsewhere wins over a choice made here.
    if (latest.current && next.controls.plan_mode !== latest.current.controls.plan_mode && !planSaving.current) setPlanChoice(null);
    latest.current = next;
    setView(next);
  }, []);
  useEffect(() => {
    setView(null); setCatalog(null); setDraft(null);
    latest.current = null; setPlanSupported(undefined);
    if (!client) return;
    let closed = false;
    let request = catalogs.get(client);
    if (!request) {
      request = client.request<ModelCatalog>("/model-catalog");
      catalogs.set(client, request);
    }
    void request.then(nextCatalog => { if (!closed) setCatalog(nextCatalog); })
      .catch(() => {
        catalogs.delete(client);
        if (!closed) showToast({ message: copy.chat.modelFailed, tone: "error" });
      });
    return () => { closed = true; };
  }, [client, sessionId, copy]);
  useControlUpdates(sessionId, newChat, receive, setPlanSupported, lookup);
  useCatalogRefresh(view, catalog, setCatalog);
  const controls = sessionId ? view?.controls : draft ?? (catalog && settings ? draftControls(catalog, settings) ?? undefined : undefined);
  const models = catalog?.registered_models?.length ? catalog.registered_models : catalog?.models ?? [];
  const current = models.find(model => model.model_ref === controls?.model);
  const apply = async (patch: { model?: string; reasoning_effort?: ReasoningEffort; plan_mode?: boolean }): Promise<boolean> => {
    if (!client || !controls) return false;
    const model = models.find(item => item.model_ref === patch.model);
    if (model && model.model_ref !== controls.model && !model.reasoning_efforts.includes(controls.reasoning_effort)) {
      patch = { ...patch, reasoning_effort: model.default_reasoning_effort };
    }
    if (!sessionId) { setDraft({ model: patch.model ?? controls.model, reasoning_effort: patch.reasoning_effort ?? controls.reasoning_effort }); return true; }
    try {
      const next = await client.request<SessionControlsView>(`/sessions/${encodeURIComponent(sessionId)}/controls`, { method: "PATCH", body: patch });
      receive(next);
      return true;
    } catch {
      showToast({ message: patch.plan_mode !== undefined ? appCopy.interfacePanels.controlsFailed : copy.chat.modelFailed, tone: "error" });
      return false;
    }
  };
  // Accepting a proposal turns the mode off, also a choice that was never saved.
  const accepted = (next: SessionControlsView) => { setPlanChoice(null); receive(next); };
  const storedPlanMode = (sessionId ? view?.controls.plan_mode : settings?.plan_mode_default) ?? false;
  const planMode = planSupported !== false && (planChoice ?? storedPlanMode);
  const setPlanMode = async (on: boolean) => {
    setPlanChoice(on);
    if (!sessionId) return;
    planSaving.current++;
    const saved = await apply({ plan_mode: on });
    planSaving.current--;
    // A choice that could not be saved stays, and goes with the message.
    if (saved && !planSaving.current) setPlanChoice(null);
  };
  /** Sent with a message when the mode was chosen here and not saved yet, or the shown mode is not the stored one. */
  const planOverride = planChoice === null && planMode === storedPlanMode ? undefined : planMode;
  const retrySupport = () => { if (planSupported === null) setLookup(value => value + 1); };
  return { controls, models, current, apply, accepted, planMode, planSupported, retrySupport, setPlanMode, planOverride };
}

export type ChatControls = ReturnType<typeof useControls>;
