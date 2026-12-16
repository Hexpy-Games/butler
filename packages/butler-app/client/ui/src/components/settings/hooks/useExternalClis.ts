import { useCallback, useEffect, useRef, useState } from "react";
import { appCopy } from "@/app/copy";
import { notifyError } from "@/app/notifications";
import { isMissingRoute } from "@/app/setupConnection";
import { useButlerStore } from "@/app/store";
import { SIGN_IN_POLL_MS } from "@/components/first-run/useSignIn";
import {
  cancelClaudeLogin,
  getExternalClis,
  refreshExternalClis,
  startClaudeLogin,
  type ExternalCli,
  type ExternalCliStatus,
  type ExternalClisView,
} from "../externalClisApi";
import { fetchModelCatalog } from "../savedKeysApi";

function usePendingPoll(active: boolean, pollFn: () => Promise<void>) {
  useEffect(() => {
    if (!active) return undefined;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const schedule = () => {
      timer = setTimeout(() => {
        void pollFn().finally(() => {
          if (!cancelled) schedule();
        });
      }, SIGN_IN_POLL_MS);
    };
    schedule();
    return () => {
      cancelled = true;
      if (timer !== undefined) clearTimeout(timer);
    };
  }, [active, pollFn]);
}

export function useExternalClis() {
  const [state, setState] = useState<"loading" | "ready" | "error" | "unsupported">("loading");
  const [clis, setClis] = useState<ExternalCli[]>([]);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(true);
  const acting = useRef(false);
  const prevStatus = useRef<Map<string, ExternalCliStatus>>(new Map());
  const setModelCatalog = useButlerStore((store) => store.setModelCatalog);

  const apply = useCallback((result: ExternalClisView) => {
    const statusChanged = result.clis.some((cli) => {
      const previous = prevStatus.current.get(cli.id);
      return previous !== undefined && previous !== cli.status;
    });
    prevStatus.current = new Map(result.clis.map((cli) => [cli.id, cli.status]));
    setClis(result.clis);
    setState("ready");
    if (statusChanged) {
      void fetchModelCatalog()
        .then((catalog) => {
          if (mounted.current) setModelCatalog(catalog);
        })
        .catch(() => { /* The next catalog read recovers independently. */ });
    }
  }, [setModelCatalog]);

  const load = useCallback(async (quiet = false) => {
    if (!quiet) setState("loading");
    try {
      const result = await getExternalClis();
      if (!mounted.current) return;
      apply(result);
    } catch (error) {
      if (!mounted.current) return;
      if (isMissingRoute(error)) {
        setState("unsupported");
      } else if (!quiet) {
        setState("error");
      }
    }
  }, [apply]);

  useEffect(() => {
    mounted.current = true;
    void load();
    return () => { mounted.current = false; };
  }, [load]);

  const pollQuiet = useCallback(() => load(true), [load]);
  usePendingPoll(clis.some((cli) => cli.login?.status === "pending"), pollQuiet);

  const runAction = useCallback(async (action: () => Promise<ExternalClisView>) => {
    if (acting.current) return;
    acting.current = true;
    setBusy(true);
    try {
      const result = await action();
      if (mounted.current) apply(result);
    } catch (error) {
      notifyError(error, appCopy.settings.mySubscriptions.failed, { id: "external-clis" });
    } finally {
      acting.current = false;
      if (mounted.current) setBusy(false);
    }
  }, [apply]);

  return {
    state,
    clis,
    busy,
    reload: () => load(),
    refresh: () => runAction(refreshExternalClis),
    startLogin: () => runAction(startClaudeLogin),
    cancelLogin: () => runAction(cancelClaudeLogin),
  };
}
