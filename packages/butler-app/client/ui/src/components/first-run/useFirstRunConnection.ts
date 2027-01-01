import { useEffect, useRef, useState } from "react";
import { chatGptCodexAccount } from "@/app/setupSignIn.ts";
import { connectionCardId, PROVIDER_CARDS, type FirstRunProviderCardId, type LocalModelOption } from "@/app/setupProviders.ts";
import { useButlerStore } from "@/app/store.ts";
import type { ModelCatalogView, SettingsView } from "@/app/types.ts";
import { useChatGptAccount } from "../chatgpt/useChatGptAccount";
import { useConnectionCommit } from "./useConnectionCommit";
import { useFirstRunImports } from "./useFirstRunImports";
import type { FirstRunMode } from "./useFirstRunFlow";
import type { FirstRunScreen, FirstRunScreens } from "./useFirstRunScreens";
import { useLocalModelServers } from "./useLocalModelServers";
import { useOnlineStatus } from "./useOnlineStatus";
import type { SetupReadinessController } from "./useSetupReadiness";
import { useSignIn } from "./useSignIn";
import { importable } from "./useAgentPicks";

/** "Connected" stays on screen this long in the first run. */
const CONNECTED_MS = 500;

export type ConnectView =
  | { kind: "list" }
  | { kind: "signin"; cardId: FirstRunProviderCardId }
  | { kind: "key"; cardId: FirstRunProviderCardId }
  | { kind: "custom" }
  | { kind: "customModels"; options: LocalModelOption[]; apiKey?: string };

/** The card of the model Butler uses now; only "Run setup again" shows it. */
function currentCardId(mode: FirstRunMode, modelRef: string, catalog: ModelCatalogView): FirstRunProviderCardId | null {
  if (mode !== "rerun" || !modelRef) return null;
  const model = [...(catalog.registered_models ?? []), ...catalog.models].find((entry) => entry.model_ref === modelRef);
  return connectionCardId(model);
}

/** ② for a card: sign-in, its key form, or Other (models on this computer plus a server address). */
function connectionView(cardId: FirstRunProviderCardId): ConnectView {
  const kind = PROVIDER_CARDS[cardId].kind;
  return kind === "custom" ? { kind } : { kind, cardId };
}

/** The AI step and the import that follows it. */
export function useFirstRunConnection({ mode, language, screens, setup, acceptedAt, afterAi, onCancel }: {
  mode: FirstRunMode;
  language: SettingsView["language"];
  screens: FirstRunScreens;
  setup: SetupReadinessController;
  acceptedAt: string | null;
  /** Where an exit of this step leads, given the screen it heads for. */
  afterAi: (next: FirstRunScreen) => FirstRunScreen;
  onCancel?: () => void;
}) {
  const { screen } = screens;
  const [view, setView] = useState<ConnectView>({ kind: "list" });
  /** A connection made on this visit moves on by itself. */
  const [advanceOnConnect, setAdvanceOnConnect] = useState(false);
  const current = useButlerStore((state) => currentCardId(mode, state.settings.model, state.modelCatalog));
  const commit = useConnectionCommit({ readinessStatus: setup.readiness.status, acceptedAt, language, resume: mode === "first-run" });
  const signing = useFirstRunSignIns();
  const local = useLocalModelServers({ enabled: screen === "connect", agentReady: setup.readiness.status === "ready" });
  const online = useOnlineStatus();
  const imports = useFirstRunImports(mode === "first-run" && (screen === "connect" || screen === "import") && setup.readiness.status === "ready");
  const sources = imports.agentImport.sources;
  const bring = Boolean(sources?.some(importable));

  const leave = useRef(() => {});
  leave.current = () => {
    setAdvanceOnConnect(false);
    screens.go(afterAi(mode !== "first-run" ? "ready" : sources !== null && !bring ? "learn" : "import"));
  };
  useEffect(() => {
    // Not while a submit is waiting: a late answer for another card must not move the screen.
    if (screen !== "connect" || !advanceOnConnect || !commit.accepted || commit.pending) return;
    screens.then(() => leave.current(), mode === "first-run" ? CONNECTED_MS : 0);
  }, [screen, advanceOnConnect, commit.accepted, commit.pending]);
  // Nothing to bring over, also when the search failed.
  useEffect(() => { if (screen === "import" && sources !== null && !bring) screens.go("learn"); }, [screen, sources, bring]);

  const connect = (connection: Parameters<typeof commit.submit>[0]) => {
    setAdvanceOnConnect(true);
    commit.submit(connection);
  };
  /** The AI this setup has connected, or saved and waiting for the agent. */
  const live = commit.connected?.cardId ?? commit.savedCardId;
  const backToList = () => {
    screens.cancel();
    signing.leave();
    // A connection that works stays until another one takes its place.
    if (live) commit.keep();
    else commit.clear();
    setAdvanceOnConnect(false);
    setView({ kind: "list" });
  };
  const actions = connectionActions({ connect, current, setView });
  /**
   * Selecting a provider opens its connection screen. The connected sign-in just goes on; a connected key or server
   * opens its form again, to correct what was entered. One still waiting for the agent goes back to waiting.
   */
  const pick = (cardId: FirstRunProviderCardId) => {
    if (cardId !== live) commit.clear();
    else if (!commit.connected) return screens.go("finishing");
    else if (PROVIDER_CARDS[cardId].kind === "signin") return leave.current();
    else commit.replace();
    setView(connectionView(cardId));
  };
  return {
    view, commit, local, online, ...signing, ...imports, bring,
    ...actions,
    pick,
    currentCardId: live ?? current,
    backToList,
    leaveAi: () => leave.current(),
    /** Shows the live connection's own screen again, also after a resume, which has none yet. */
    showConnection: () => {
      const cardId = commit.connected?.cardId ?? commit.savedCardId;
      if (view.kind === "list" && cardId) setView(connectionView(cardId));
    },
    cancel: () => { signing.leave(); onCancel?.(); },
    finishImport: () => screens.go("learn"),
  };
}

function useFirstRunSignIns() {
  const chatgpt = useChatGptAccount({ standalone: true });
  const signIn = useSignIn({ onSignedIn: () => { void chatgpt.refresh(); } });
  const codexAccount = useChatGptAccount({ standalone: true, read: chatGptCodexAccount });
  const codexSignIn = useSignIn({ onSignedIn: () => { void codexAccount.refresh(); } });
  return { chatgpt, signIn, codexAccount, codexSignIn, leave: () => { signIn.leave(); codexSignIn.leave(); } };
}

function connectionActions({ connect, current, setView }: {
  connect: ReturnType<typeof useConnectionCommit>["submit"];
  current: FirstRunProviderCardId | null;
  setView: (view: ConnectView) => void;
}) {
  const hosted = (cardId: FirstRunProviderCardId, authType: "api_key" | "chatgpt_oauth" | "chatgpt_codex", providerId: string, credentialId?: string) =>
    connect({
      kind: "hosted", cardId, providerId, authType, credentialId,
      // Routine presets are for a new AI; the AI already in use keeps its model and effort.
      keepDefaults: current === cardId,
    });
  return {
    showCustomModels: (options: LocalModelOption[], apiKey?: string) => setView({ kind: "customModels", options, apiKey }),
    connectAndAdvance: (cardId: FirstRunProviderCardId, option: LocalModelOption, apiKey?: string) => connect({ kind: "local", cardId, option, apiKey }),
    connectKey: (cardId: FirstRunProviderCardId, credentialId: string) => hosted(cardId, "api_key", PROVIDER_CARDS[cardId].providerId ?? cardId, credentialId),
    connectChatGpt: () => hosted("chatgpt", "chatgpt_oauth", "openai"),
    connectCodex: () => hosted("chatgptCodex", "chatgpt_codex", "openai"),
  };
}
