import { useEffect, useRef, useState } from "react";
import { useButlerVault } from "../vault/useButlerVault";
import type { FirstRunScreens } from "./useFirstRunScreens";

/** The vault question, asked only where a password is the sole way to lock it, and what follows the memory answer. */
export function useFirstRunVaultStep(screens: FirstRunScreens) {
  const vault = useButlerVault();
  // Decided once, when the view first loads: turning the vault on keeps its step.
  const offered = useRef<boolean | null>(null);
  if (offered.current === null && (vault.state === "ready" || vault.state === "unsupported")) {
    offered.current = Boolean(vault.view?.state === "off" && !vault.view.available && !vault.view.declined);
  }
  const vaultOffered = offered.current ?? false;
  const unanswered = vaultOffered && vault.view?.state === "off" && !vault.view.declined;
  const [waiting, setWaiting] = useState<{ still: () => boolean } | null>(null);
  const retried = useRef(false);
  useEffect(() => {
    if (!waiting || vault.state === "loading") return;
    if (vault.state === "error" && !retried.current) {
      retried.current = true;
      vault.reload();
      return;
    }
    setWaiting(null);
    if (waiting.still()) screens.go(unanswered ? "vault" : "connect");
  }, [waiting, vault.state]);
  return {
    vault,
    vaultOffered,
    unanswered,
    /** Memory is saved: on to the vault or the AI step, once the vault has been read. */
    afterMemory: () => setWaiting({ still: screens.here() }),
    forget: () => setWaiting(null),
  };
}
