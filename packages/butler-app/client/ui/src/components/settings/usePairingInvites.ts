import { useCallback, useEffect, useRef, useState } from "react";
import { appCopy } from "@/app/copy.ts";
import { notifyError } from "@/app/notifications.ts";
import { createInvite, listInvites, revokeInvite, type CreatedInvite, type PairingInvite } from "./securityApi";

export function usePairingInvites(enabled: boolean) {
  const [invites, setInvites] = useState<PairingInvite[]>([]);
  const [state, setState] = useState<"loading" | "error" | "ready">("loading");
  const [busy, setBusy] = useState(false);
  const mounted = useRef(false);
  const revision = useRef(0);
  const pending = useRef(false);
  const refresh = useCallback(async () => {
    const request = ++revision.current;
    try {
      const next = await listInvites();
      if (mounted.current && request === revision.current) {
        setInvites(next);
        setState("ready");
      }
    } catch {
      if (mounted.current && request === revision.current) setState("error");
    }
  }, []);
  useEffect(() => {
    if (!enabled) {
      setInvites([]);
      setState("loading");
      setBusy(false);
      return;
    }
    mounted.current = true;
    void refresh();
    return () => { mounted.current = false; revision.current++; };
  }, [enabled, refresh]);

  async function create(uses: number, days: number): Promise<CreatedInvite | null> {
    if (!mounted.current || pending.current) return null;
    pending.current = true;
    setBusy(true);
    try {
      const result = await createInvite(uses, days);
      await refresh();
      return result;
    } catch (error) {
      if (mounted.current) notifyError(error, appCopy.settings.security.inviteFailed);
      return null;
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function revoke(id: string) {
    if (!mounted.current || pending.current) return;
    pending.current = true;
    setBusy(true);
    try {
      await revokeInvite(id);
      await refresh();
    } catch (error) {
      if (mounted.current) notifyError(error, appCopy.settings.security.inviteRevokeFailed);
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  return { invites, state, busy, refresh, create, revoke };
}
