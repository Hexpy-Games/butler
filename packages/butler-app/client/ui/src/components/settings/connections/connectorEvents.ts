import { create } from "zustand";
import { readMailConnected } from "@/app/newChat.ts";
import type { TimelineEvent } from "@/app/types";
import { useNewChatStore } from "@/stores/newChatStore.ts";

export const useConnectorVersion = create<{ version: number }>(() => ({ version: 0 }));
export function publishConnectorEvent(event: TimelineEvent) {
  if (event.type !== "connectors.changed") return;
  useConnectorVersion.setState(s => ({ version: s.version + 1 }));
  // The event names an account, not its connector: while a new chat offers mail, a connection is read once.
  if (event.payload?.state === "connected" && useNewChatStore.getState().mailConnected === false) {
    readMailConnected().then(mailConnected => useNewChatStore.setState({ mailConnected })).catch(() => {});
  }
}
