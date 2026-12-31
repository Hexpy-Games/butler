import { useCallback, useLayoutEffect, useRef } from "react";
import { useMessageNavigation } from "@/app/messageNavigation";
import type { ConversationScrollState } from "./useConversationAutoScroll";

export function useMessagePage(
  activeChatId: string,
  scrollToBottom: ConversationScrollState["scrollToBottom"],
) {
  const detached = useMessageNavigation(state => state.page?.sessionId === activeChatId);
  const latestScroll = useRef(scrollToBottom);
  const wasDetached = useRef(false);
  useLayoutEffect(() => { latestScroll.current = scrollToBottom; }, [scrollToBottom]);

  const returnToBottom = useCallback(() => {
    if (detached) useMessageNavigation.setState({ page: null });
    else latestScroll.current({ behavior: "smooth" });
  }, [detached]);

  useLayoutEffect(() => {
    const returning = wasDetached.current && !detached;
    wasDetached.current = detached;
    if (!returning) return;
    const frame = requestAnimationFrame(() => latestScroll.current());
    return () => cancelAnimationFrame(frame);
  }, [activeChatId, detached]);

  useLayoutEffect(() => () => {
    wasDetached.current = false;
    if (useMessageNavigation.getState().page?.sessionId === activeChatId) {
      useMessageNavigation.setState({ page: null });
    }
  }, [activeChatId]);

  return { detached, returnToBottom };
}
