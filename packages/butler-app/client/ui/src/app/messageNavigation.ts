import { create } from "zustand";
import { appCopy } from "./copy";
import { notifyError } from "./notifications";
import { api } from "./api";
import { useButlerStore } from "./store";
import type { SessionView } from "./types";

export const useMessageNavigation = create<{ target: { sessionId: string; messageId: string } | null }>(() => ({ target: null }));

export async function openBranchSource(sessionId: string): Promise<void> {
  await openSourcePage(sessionId);
}

export async function openMessage(sessionId: string, messageId: string): Promise<void> {
  const state = useButlerStore.getState();
  if (state.activeChatId === sessionId && state.messages.some(message => message.id === messageId)) {
    useMessageNavigation.setState({ target: { sessionId, messageId } });
    return;
  }
  try {
    await openSourcePage(sessionId, messageId);
  } catch {
    notifyError(undefined, appCopy.conversation.quotes.sourceUnavailable);
  }
}

async function openSourcePage(sessionId: string, messageId?: string): Promise<void> {
  const result = await api<{ view: SessionView; messageId: string }>("/space/branch-source", {
    method: "POST", body: JSON.stringify({ sessionId, messageId }),
  });
  const store = useButlerStore.getState();
  if (store.activeChatId !== result.view.session_id) await store.openSession(result.view.session_id);
  // Replace the visible window so an older source is not pruned behind the latest page.
  useButlerStore.setState({ messages: [] });
  useButlerStore.getState().setSessionView(result.view);
  useMessageNavigation.setState({ target: { sessionId: result.view.session_id, messageId: result.messageId } });
}
