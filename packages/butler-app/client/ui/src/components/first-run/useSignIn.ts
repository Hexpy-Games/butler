import { openExternalSignIn } from "@/app/openExternalSignIn";
import { useEffect, useRef, useState, type RefObject } from "react";
import { cancelSignIn, signInStatus, startSignIn, type SignInSession, type SignInKind } from "@/app/setupSignIn.ts";
import type { OpenAIOAuthLoginResult } from "@/components/settings/modelManagementApi";

export interface SignInTransport {
  start(input: { force?: boolean; kind?: SignInKind }): Promise<SignInSession>;
  status(session: SignInSession): Promise<OpenAIOAuthLoginResult>;
  cancel(session: SignInSession): Promise<OpenAIOAuthLoginResult | undefined>;
  /** Whether this transport offers the legacy sign-in. */
  legacy?: boolean;
}

const SETUP_SIGN_IN: SignInTransport = { start: startSignIn, status: signInStatus, cancel: cancelSignIn, legacy: true };

export const SIGN_IN_POLL_MS = 1000;
/** A sign-in with no answer for this long times out. */
export const SIGN_IN_TIMEOUT_MS = 5 * 60 * 1000;

export type SignInPhase = "idle" | "starting" | "waiting" | "cancelled" | "timedout" | "failed";

const SIGNED_IN = new Set<OpenAIOAuthLoginResult["status"]>(["completed", "profile_exists"]);
const OPEN = new Set<OpenAIOAuthLoginResult["status"]>(["starting", "pending"]);

/**
 * ChatGPT sign-in. Starting it opens the system browser (the app opens the
 * agent flow's `auth_url`); the app
 * then waits for the browser to finish, with Cancel and "Copy link" as the
 * ways out.
 */
export function useSignIn({ onSignedIn, transport = SETUP_SIGN_IN }: { onSignedIn: () => void; transport?: SignInTransport }) {
  const [phase, setPhase] = useState<SignInPhase>("idle");
  const [session, setSession] = useState<SignInSession | null>(null);
  const [copied, setCopied] = useState(false);
  const [kind, setKind] = useState<SignInKind>("default");
  const run = useRef(0);
  const polling = useRef(false);
  const opened = useRef<string | null>(null);
  const signedIn = useRef(onSignedIn);
  signedIn.current = onSignedIn;

  function settle(id: number, current: SignInSession, result: OpenAIOAuthLoginResult): void {
    if (id !== run.current) return;
    const next = { ...current, view: { ...current.view, ...result } };
    setSession(next);
    if (next.backend === "agent" && next.view.auth_url && opened.current !== next.view.auth_url) {
      opened.current = next.view.auth_url;
      openExternalSignIn(next.view.auth_url);
    }
    if (SIGNED_IN.has(result.status)) {
      run.current += 1;
      setPhase("idle");
      signedIn.current();
    } else if (result.status === "cancelled" || result.status === "failed") {
      setPhase(result.error === "oauth_timeout" ? "timedout" : result.error === "oauth_denied" ? "idle" : result.status);
    } else if (OPEN.has(result.status)) {
      setPhase("waiting");
    }
  }

  async function start(input: { force?: boolean; kind?: SignInKind } = {}): Promise<void> {
    const id = ++run.current;
    setPhase("starting");
    setSession(null);
    setCopied(false);
    setKind(input.kind ?? "default");
    opened.current = null;
    try {
      const started = await transport.start(input);
      settle(id, started, started.view);
    } catch {
      if (id === run.current) setPhase("failed");
    }
  }

  useSignInPolling({ phase, session, run, polling, settle, cancel, status: transport.status });

  async function cancel(reason: "cancelled" | "timedout" = "cancelled"): Promise<void> {
    const id = ++run.current;
    setPhase(reason);
    if (!session) return;
    const result = await transport.cancel(session).catch(() => undefined);
    // A cancel that lands after the code exchange answers `completed`: the sign-in went through.
    if (id === run.current && result && SIGNED_IN.has(result.status)) {
      setSession({ ...session, view: { ...session.view, ...result } });
      setPhase("idle");
      signedIn.current();
    }
  }

  /** Leave the sign-in screen; a pending sign-in is cancelled. */
  function leave(): void {
    if (phase === "waiting" || phase === "starting") void cancel();
    run.current += 1;
    setPhase("idle");
  }

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(timer);
  }, [copied]);
  const label = session?.view.label;
  const account = label?.includes("@") ? label : undefined;
  function reopen(): void {
    if (session?.view.auth_url) openExternalSignIn(session.view.auth_url);
  }
  return { phase, account, view: session?.view, copied, kind, legacy: transport.legacy === true, canCopyLink: Boolean(session?.view.auth_url), start, cancel: () => cancel(), copyLink: () => copySignInLink(session?.view.auth_url, setCopied), reopen, leave };
}

/** Poll only the active flow; a timeout cancels its listener and has its own screen state. */
function useSignInPolling({ phase, session, run, polling, settle, cancel, status }: {
  phase: SignInPhase;
  session: SignInSession | null;
  run: RefObject<number>;
  polling: RefObject<boolean>;
  settle: (id: number, current: SignInSession, result: OpenAIOAuthLoginResult) => void;
  cancel: (reason: "timedout") => Promise<void>;
  status: SignInTransport["status"];
}) {
  useEffect(() => {
    if (phase !== "waiting" || !session) return undefined;
    const id = run.current;
    const current = session;
    const startedAt = Date.now();
    const timer = setInterval(() => {
      if (Date.now() - startedAt > SIGN_IN_TIMEOUT_MS) {
        void cancel("timedout");
        return;
      }
      if (polling.current) return;
      polling.current = true;
      status(current)
        .then((result) => settle(id, current, result))
        .catch(() => undefined)
        .finally(() => {
          polling.current = false;
        });
    }, SIGN_IN_POLL_MS);
    return () => clearInterval(timer);
    // Poll once per waiting flow; later views of the same flow do not restart it.
  }, [phase, session?.view.flow_id]);

}

async function copySignInLink(url: string | undefined, setCopied: (copied: boolean) => void): Promise<void> {
  if (!url) return;
  try {
    await navigator.clipboard.writeText(url);
    setCopied(true);
  } catch {
    setCopied(false);
  }
}
