import { connectionCardId, type FirstRunProviderCardId } from "@/app/setupProviders.ts";
import { useEffect, useRef, useState } from "react";
import { consentAcceptedPatch, consentIsCurrent } from "@/app/onboarding.ts";
import { commitConnection, type PendingConnection } from "@/app/setupConnection.ts";
import type { SetupReadinessStatus } from "@/app/setupReadiness.ts";
import { useButlerStore } from "@/app/store.ts";
import type { SettingsView } from "@/app/types.ts";

/** The onboarding gate loads authoritative settings and catalog before mounting setup. */
export function savedConnection(resume: boolean) {
  const { settings, modelCatalog } = useButlerStore.getState();
  if (!resume || !settings.onboarding?.accepted_at || !consentIsCurrent(settings.onboarding) || settings.onboarding.completed_at) return null;
  const model = modelCatalog.registered_models?.find((entry) => entry.model_ref === settings.model);
  const cardId = connectionCardId(model);
  return cardId ? { cardId, settings } : null;
}

/**
 * Waits for readiness, registers the chosen model and persists consent.
 * Reply-language confirmation owns onboarding completion.
 */
export function useConnectionCommit({ readinessStatus, acceptedAt, language, resume }: {
  readinessStatus: SetupReadinessStatus;
  acceptedAt: string | null;
  language: SettingsView["language"];
  resume: boolean;
}) {
  const [saved, setSaved] = useState(() => savedConnection(resume));
  const [pending, setPending] = useState<PendingConnection | null>(null);
  const [committing, setCommitting] = useState(false);
  const [failed, setFailed] = useState(false);
  const inFlight = useRef(false);
  const mounted = useRef(true);
  const latest = useRef(pending);
  latest.current = pending;
  /** The live connection's form is open again; the connection stays until a new one is accepted. */
  const [replacing, setReplacing] = useState(false);
  const [connected, setConnected] = useState<{ cardId: FirstRunProviderCardId; settings: SettingsView } | null>(null);

  useEffect(() => () => {
    mounted.current = false;
  }, []);

  useEffect(() => {
    if (!pending || failed || inFlight.current || readinessStatus !== "ready") return;
    inFlight.current = true;
    setCommitting(true);
    const now = new Date().toISOString();
    commitConnection({
      connection: pending,
      language,
      onboarding: (current) => consentAcceptedPatch(current, acceptedAt ?? now).onboarding,
    }).then((result) => {
      useButlerStore.getState().setModelCatalog(result.catalog);
      useButlerStore.getState().setSettings(result.settings);
      if (!mounted.current) return;
      setSaved(null);
      setPending((next) => next === pending ? null : next);
      setReplacing(false);
      setConnected({ cardId: pending.cardId, settings: result.settings });
    }).catch(() => {
      // A connection the user left has nothing to retry.
      if (mounted.current && latest.current === pending) setFailed(true);
    }).finally(() => {
      inFlight.current = false;
      if (mounted.current) setCommitting(false);
    });
  }, [acceptedAt, committing, failed, language, pending, readinessStatus]);

  useEffect(() => {
    if (saved && readinessStatus === "ready") setConnected(saved);
  }, [readinessStatus, saved]);

  return {
    connected,
    /** What the open form shows as done: nothing while a replacement is being entered. */
    accepted: replacing ? null : connected,
    savedCardId: saved?.cardId,
    pending,
    committing,
    failed,
    /** A choice is made but Butler is still getting ready. */
    waitingForReady: Boolean(saved && !connected) || (Boolean(pending) && readinessStatus !== "ready"),
    submit: (connection: PendingConnection) => {
      setFailed(false);
      setPending(connection);
    },
    retry: () => setFailed(false),
    replace: () => setReplacing(true),
    /** Drops a replacement that was not submitted or not accepted. */
    keep: () => {
      setFailed(false);
      setPending(null);
      setReplacing(false);
    },
    clear: () => {
      setReplacing(false);
      setFailed(false);
      setSaved(null);
      setPending(null);
      setConnected(null);
    },
  };
}
