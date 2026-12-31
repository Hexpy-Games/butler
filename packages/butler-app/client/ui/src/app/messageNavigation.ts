import { create } from "zustand";
import { withQuestionAnswers } from "@/components/conversation/userQuestions";
import { appCopy } from "./copy";
import { notifyError } from "./notifications";
import { api } from "./api";
import { messageListViewFromSessionView, useButlerStore } from "./store";
import type { MessageRecord, SessionView } from "./types";

export const useMessageNavigation = create<{
  target: { sessionId: string; messageId: string } | null;
  page: { sessionId: string; messages: MessageRecord[] } | null;
}>(() => ({ target: null, page: null }));

export function showLatestMessages() {
  useMessageNavigation.setState({ page: null });
}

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
  if (state.activeChatId === sessionId) {
    const { page } = useMessageNavigation.getState();
    if (page?.sessionId === sessionId && page.messages.some(message => message.id === messageId)) {
      useMessageNavigation.setState({ target: { sessionId, messageId } });
      return;
    }
    if (state.messages.some(message => message.id === messageId)) {
      useMessageNavigation.setState({ page: null, target: { sessionId, messageId } });
      return;
    }
  }
  try {
    const result = await api<{ view: SessionView; messageId: string }>("/space/branch-source", {
      method: "POST", body: JSON.stringify({ sessionId, messageId }),
    });
    if (useButlerStore.getState().activeChatId !== sessionId) return;
    const messages = messageListViewFromSessionView(result.view).messages;
    const answers = (result.view.question_answers ?? []).filter(answer => messages.some(message =>
      answer.source_turn_id === message.turn_id || answer.followup_message_id === message.id,
    ));
    useMessageNavigation.setState({
      page: {
        sessionId,
        messages: withQuestionAnswers(messages, answers),
      },
      target: { sessionId, messageId: result.messageId },
    });
  } catch {
    if (useButlerStore.getState().activeChatId === sessionId) {
      notifyError(undefined, appCopy.conversation.quotes.sourceUnavailable);
    }
  }
}
