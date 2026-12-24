import { useButlerVault } from "../vault/useButlerVault";
import { useChatGptAccount } from "../chatgpt/useChatGptAccount";
import { chatGptCodexAccount } from "@/app/setupSignIn.ts";
import { useEffect, useRef, useState } from "react";
import { setAppCopyLanguage } from "@/app/copy.ts";
import { detectFirstRunLanguage, firstRunCopy, type FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { connectionCardId, type FirstRunProviderCardId, type LocalModelOption } from "@/app/setupProviders.ts";
import { useButlerStore } from "@/app/store.ts";
import type { ModelCatalogView } from "@/app/types.ts";
import { useWelcomeConsent } from "./useWelcomeConsent";
import { useReplyLanguage } from "./useReplyLanguage";
import { useConnectionCommit } from "./useConnectionCommit";
import { useLocalModelServers } from "./useLocalModelServers";
import { useMemoryChoice } from "./useMemoryChoice";
import { useOnlineStatus } from "./useOnlineStatus";
import { useSetupReadiness } from "./useSetupReadiness";
import { useSignIn } from "./useSignIn";
import { useFirstRunImports } from "./useFirstRunImports";
import { useFirstRunStages, connectionActions } from "./useFirstRunStages";
import type { FirstRunStep } from "./FirstRunSteps";

export type AiStage = "pick" | "auth" | "reply";

/** `first-run`: welcome, consent, memory, pick an AI, optional import from other AI tools, then finish. `consent`: a newer consent only. `rerun`: from Settings, cancellable. */
export type FirstRunMode = "first-run" | "consent" | "rerun";

export type ConnectView =
  | { kind: "list" }
  | { kind: "signin"; cardId: FirstRunProviderCardId }
  | { kind: "key"; cardId: FirstRunProviderCardId }
  | { kind: "custom" }
  | { kind: "customModels"; options: LocalModelOption[]; apiKey?: string };

/** What the first run connected, for the landing toast; null when no connection changes. */
export type FirstRunResult = { cardId: FirstRunProviderCardId } | null;

/** The card of the model Butler uses now; only "Run setup again" shows it. */
function currentCardId(mode: FirstRunMode, modelRef: string, catalog: ModelCatalogView): FirstRunProviderCardId | null {
  if (mode !== "rerun" || !modelRef) return null;
  const model = [...(catalog.registered_models ?? []), ...catalog.models].find((entry) => entry.model_ref === modelRef);
  return connectionCardId(model);
}

function initialLanguage(mode: FirstRunMode): FirstRunLanguage {
  if (mode !== "first-run") return useButlerStore.getState().settings.language;
  return detectFirstRunLanguage(typeof navigator === "undefined" ? [] : navigator.languages);
}

/** Navigation stays local; declining never changes durable onboarding. */
function useConsentScreen(mode: FirstRunMode, vaultOffered: boolean) {
  const [screen, setScreen] = useState<"welcome" | "consent" | "memory" | "vault" | "connect">(mode === "consent" ? "consent" : "welcome");
  const [focusStart, setFocusStart] = useState(false);
  return {
    screen, setScreen, focusStart,
    start: () => setScreen("consent"),
    backToWelcome: () => { setFocusStart(true); setScreen("welcome"); },
    backToConsent: () => setScreen("consent"),
    /** First run returns to the memory step; renewal and rerun to consent. */
    backFromConnect: () => setScreen(mode === "first-run" ? vaultOffered ? "vault" : "memory" : "consent"),
    decline: (clearAcceptance: () => void) => {
      clearAcceptance();
      setFocusStart(true);
      setScreen("welcome");
    },
  };
}

export function useFirstRunFlow({ mode, onComplete, onCancel }: {
  mode: FirstRunMode;
  onComplete: (result: FirstRunResult) => void;
  /** Rerun only: leave without changing anything. */
  onCancel?: () => void;
}) {
  const [language, setLanguage] = useState<FirstRunLanguage>(() => initialLanguage(mode));
  const vault = useButlerVault();
  // Decided once, when the view first loads: turning the vault on keeps its step.
  const offered = useRef<boolean | null>(null);
  if (offered.current === null && vault.state !== "loading") {
    offered.current = Boolean(vault.view?.state === "off" && !vault.view.declined);
  }
  const vaultOffered = offered.current ?? false;
  const navigation = useConsentScreen(mode, vaultOffered);
  const { screen, setScreen, focusStart } = navigation;
  const stages = useFirstRunStages(mode);
  const { view, importDone, authDone, replyDone, advanceOnConnect, setAuthDone, setReplyDone, setAdvanceOnConnect } = stages;
  const copy = firstRunCopy[language];
  const { acceptedAt, savingConsent, agree, clearAcceptance } = useWelcomeConsent({
    language, onAgree: () => setScreen(mode === "first-run" ? "memory" : "connect"),
  });
  const setup = useSetupReadiness();
  const memory = useMemoryChoice({ setup, saveFailed: copy.memoryChoice.saveFailed, onSaved: () => setScreen(vaultOffered ? "vault" : "connect") });
  const online = useOnlineStatus();
  const current = useButlerStore((state) => currentCardId(mode, state.settings.model, state.modelCatalog));
  const commit = useConnectionCommit({
    readinessStatus: setup.readiness.status,
    acceptedAt,
    language,
    resume: mode === "first-run",
  });
  const reply = useReplyLanguage({ connected: commit.connected, language, onComplete, onSaved: () => setReplyDone(true) });
  // A live or saved connection is always on the AI step, also for the render before the effect below moves `screen`.
  const settled = Boolean(commit.connected) || commit.waitingForReady;
  const step: FirstRunStep = !replyDone ? settled ? "connect" : screen : mode === "first-run" && !importDone ? "import" : "ready";
  // A saved connection (resume), a confirmed ② or a model pick that just connected opens ③ (no connected ② frame first).
  const advanced = authDone || (advanceOnConnect && Boolean(commit.connected));
  const aiStage: AiStage = advanced || ((commit.connected || commit.savedCardId) && view.kind === "list") ? "reply" : view.kind === "list" ? "pick" : "auth";
  useEffect(() => {
    if (advanceOnConnect && commit.connected) { setAdvanceOnConnect(false); setAuthDone(true); }
  }, [advanceOnConnect, commit.connected]);
  const imports = useFirstRunImports(mode === "first-run" && replyDone && setup.readiness.status === "ready");
  const local = useLocalModelServers({ enabled: step === "connect", agentReady: setup.readiness.status === "ready" });
  useEffect(() => {
    if (commit.connected) {
      setLanguage(commit.connected.settings.language);
      setScreen("connect");
    }
  }, [commit.connected]);
  const chatgpt = useChatGptAccount({ standalone: true });
  const signIn = useSignIn({ onSignedIn: () => { void chatgpt.refresh(); } });
  const connectChatGpt = () => {
    setAdvanceOnConnect(true);
    commit.submit({ kind: "hosted", cardId: "chatgpt", providerId: "openai", authType: "chatgpt_oauth", keepDefaults: current === "chatgpt" });
  };
  const codexAccount = useChatGptAccount({ standalone: true, read: chatGptCodexAccount });
  const codexSignIn = useSignIn({ onSignedIn: () => { void codexAccount.refresh(); } });
  const connectCodex = () => {
    setAdvanceOnConnect(true);
    commit.submit({ kind: "hosted", cardId: "chatgptCodex", providerId: "openai", authType: "chatgpt_codex", keepDefaults: current === "chatgptCodex" });
  };

  useEffect(() => {
    setAppCopyLanguage(language);
  }, [language]);

  // Import ①'s result is its own screen after the run (no undo in first run; Settings changes things later).
  // The result opens once every chosen tool has run, not after the first one answers.
  const agentsDone = Boolean(imports.agentImport.result) && !imports.agentImport.error && !imports.agentImport.busy;
  const agentPage = imports.agentPicks.current ? `agents:${imports.agentPicks.current.key}` : "agents";
  const importKey = agentsDone ? "agents:done" : agentPage;
  const stageKey = step === "connect" ? `connect:${aiStage}` : step === "import" ? `import:${importKey}` : step;
  // Only the AI step has substeps; import is a single page.
  const substep = step === "connect" ? { index: ["pick", "auth", "reply"].indexOf(aiStage) + 1, total: 3 } : undefined;

  return {
    mode, copy, language, setLanguage, online, screen, setScreen, step, vault, vaultOffered, focusStart, view, savingConsent, local, signIn, chatgpt, connectChatGpt, codexSignIn, codexAccount, connectCodex, commit, reply, memory,
    currentCardId: commit.connected?.cardId ?? current,
    readiness: setup.readiness,
    retryPreparation: setup.retry,
    repairPreparation: setup.repair,
    agree,
    start: navigation.start,
    ...connectionActions({ stages, commit, signIn, codexSignIn, current, onCancel }),
    aiStage, agentsDone, stageKey, substep, ...imports,
    backToWelcome: navigation.backToWelcome,
    decline: () => navigation.decline(clearAcceptance),
    backToConsent: navigation.backToConsent,
    backFromConnect: navigation.backFromConnect,
  };
}

export type FirstRunFlow = ReturnType<typeof useFirstRunFlow>;
