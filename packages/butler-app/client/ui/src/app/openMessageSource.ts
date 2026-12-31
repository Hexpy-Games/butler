import { useMessageNavigation } from "./messageNavigation";
import { useButlerStore } from "./store";

export async function openMessageSource({ sessionId, messageId }: { sessionId: string; messageId: string }) {
  const store = useButlerStore.getState();
  if (store.activeChatId !== sessionId) await store.openSession(sessionId);
  useMessageNavigation.setState({ target: { sessionId, messageId } });
}
