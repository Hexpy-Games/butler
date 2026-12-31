import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { useMessageNavigation } from "@/app/messageNavigation";
import { useButlerStore } from "@/app/store";
import type { ConversationScrollState } from "./useConversationAutoScroll";

export function useDetachedMessageList(
  activeChatId: string,
  isSending: boolean,
  scrollToBottom: ConversationScrollState["scrollToBottom"],
) {
  const detached = useMessageNavigation(state => state.detachedSessionId === activeChatId);
  const latestScroll = useRef(scrollToBottom);
  useLayoutEffect(() => { latestScroll.current = scrollToBottom; }, [scrollToBottom]);

  const returnToBottom = useCallback(async () => {
    if (useMessageNavigation.getState().detachedSessionId !== activeChatId) {
      latestScroll.current({ behavior: "smooth" });
      return;
    }
    const refreshed = await useButlerStore.getState().refreshSessionView(activeChatId, {
      snapshot: true, replaceMessages: true,
    });
    if (!refreshed || useMessageNavigation.getState().detachedSessionId !== activeChatId) return;
    useMessageNavigation.setState({ detachedSessionId: null });
    requestAnimationFrame(() => {
      if (useButlerStore.getState().activeChatId === activeChatId) latestScroll.current();
    });
  }, [activeChatId]);

  useEffect(() => {
    if (isSending && useMessageNavigation.getState().detachedSessionId === activeChatId) void returnToBottom();
  }, [activeChatId, isSending, returnToBottom]);

  useLayoutEffect(() => () => {
    if (useMessageNavigation.getState().detachedSessionId === activeChatId) {
      useMessageNavigation.setState({ detachedSessionId: null });
    }
  }, [activeChatId]);

  return { detached, returnToBottom };
}
