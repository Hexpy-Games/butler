import { create } from "zustand";
import { appCopy } from "./copy";
import { notifyError } from "./notifications";
import { api } from "./api";
import { useButlerStore } from "./store";
import type { SessionView } from "./types";

export const useMessageNavigation = create<{
  target: { sessionId: string; messageId: string } | null;
  detachedSessionId: string | null;
}>(() => ({ target: null, detachedSessionId: null }));

export async function openBranchSource(sessionId: string): Promise<void> {
  const result = await api<{ view: SessionView; messageId: string }>("/space/branch-source", {
    method: "POST", body: JSON.stringify({ sessionId }),
  });
  useButlerStore.getState().openSession(result.view.session_id);
  // Replace the visible window so an older source is not pruned behind the latest page.
  useButlerStore.setState({ messages: [] });
  useButlerStore.getState().setSessionView(result.view);
  useMessageNavigation.setState({ target: { sessionId: result.view.session_id, messageId: result.messageId } });
}

export async function openMessage(sessionId: string, messageId: string): Promise<void> {
  const state = useButlerStore.getState();
  if (state.activeChatId === sessionId && state.messages.some(message => message.id === messageId)) {
    useMessageNavigation.setState({ target: { sessionId, messageId } });
    return;
  }
  try {
    const result = await api<{ view: SessionView; messageId: string }>("/space/branch-source", {
      method: "POST", body: JSON.stringify({ sessionId, messageId }),
    });
    if (useButlerStore.getState().activeChatId !== sessionId) return;
    useButlerStore.setState({ messages: [] });
    useButlerStore.getState().setSessionView(result.view);
    useMessageNavigation.setState({
      target: { sessionId, messageId: result.messageId },
      detachedSessionId: sessionId,
    });
  } catch {
    if (useButlerStore.getState().activeChatId === sessionId) {
      notifyError(undefined, appCopy.conversation.quotes.sourceUnavailable);
    }
  }
}
