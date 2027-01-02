import { useCallback, useEffect, useRef, useState } from "react";
import { confirmAction } from "@/app/confirmation.ts";
import { appCopy } from "@/app/copy.ts";
import { isMissingRoute } from "@/app/setupConnection.ts";
import type { ButlerVaultView } from "@/app/types.ts";
import { isAdminRequiredError } from "../settings/securityApi";
import { changeButlerVaultPassword, declineButlerVault, enableButlerVault, fetchButlerVault, renewButlerVault, unlockButlerVault } from "./butlerVaultApi";

type VaultResult = { ok: true } | { ok: false; code: "vault_wrong_password" | "vault_weak_password" | "admin_credential_required" | "failed" };

export function useButlerVault() {
  const [state, setState] = useState<"loading" | "ready" | "unsupported" | "error">("loading");
  const [view, setView] = useState<ButlerVaultView | null>(null);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(true);

  const load = useCallback(() => {
    void fetchButlerVault().then((result) => {
      if (!mounted.current) return;
      setView(result);
      setState("ready");
    }).catch((error: unknown) => {
      if (mounted.current) setState(isMissingRoute(error) ? "unsupported" : "error");
    });
  }, []);

  useEffect(() => {
    mounted.current = true;
    load();
    return () => { mounted.current = false; };
  }, [load]);

  /** Reads the vault again, e.g. after a failed first read. */
  function reload(): void {
    setState("loading");
    load();
  }

  async function update(operation: () => Promise<ButlerVaultView>): Promise<VaultResult> {
    setBusy(true);
    try {
      const result = await operation();
      if (mounted.current) setView(result);
      return { ok: true };
    } catch (error: unknown) {
      if (isAdminRequiredError(error)) return { ok: false, code: "admin_credential_required" };
      const code = error && typeof error === "object" && "code" in error ? error.code : undefined;
      return { ok: false, code: code === "vault_wrong_password" || code === "vault_weak_password" ? code : "failed" };
    } finally {
      if (mounted.current) setBusy(false);
    }
  }

  async function decline(): Promise<boolean> {
    const copy = appCopy.butlerVault;
    if (!await confirmAction(copy.declineNote, {
      title: copy.declineTitle, confirmLabel: copy.declineConfirm,
      details: copy.risks.map((text) => ({ text })), destructive: false,
    })) return false;
    setBusy(true);
    try {
      const result = await declineButlerVault();
      if (mounted.current) setView(result);
      return result.declined;
    } catch {
      return false;
    } finally {
      if (mounted.current) setBusy(false);
    }
  }

  return { state, view, busy, decline, reload,
    enable: (password?: string) => update(() => enableButlerVault(password)),
    renew: () => update(renewButlerVault),
    unlock: (password: string) => update(() => unlockButlerVault(password)),
    changePassword: (current: string, next: string) => update(() => changeButlerVaultPassword(current, next)),
  };
}

/** Why only a master password can lock the vault here. */
export function passwordIntro(view: ButlerVaultView | null): string {
  return view?.password_reason === "unsigned_build" ? appCopy.butlerVault.unsignedBuild : appCopy.butlerVault.passwordIntro;
}
