import { create } from "zustand";
import { onMemoryEvent } from "@/app/memoryEvents.ts";
import type { NewChat } from "@/app/newChat.ts";

/** The general new chat as last read in this run. `briefing` is null only when the landing's read failed. */
export type RememberedNewChat = NewChat & { language: string };

interface NewChatStore {
  last: RememberedNewChat | null;
  /** The latest known mail state; null until read. */
  mailConnected: boolean | null;
  /** Read for the landing: the first screen shows it without asking again. */
  fresh: boolean;
  /** The setup is landing here: called once the title and suggestions are on screen. */
  shown: (() => void) | null;
  remember: (last: RememberedNewChat, fresh?: boolean) => void;
  /** What the landing waits for is on screen. */
  arrive: () => void;
}

export const useNewChatStore = create<NewChatStore>((set, get) => ({
  last: null,
  mailConnected: null,
  fresh: false,
  shown: null,
  remember: (last, fresh = false) => set((state) => ({ last, fresh, mailConnected: last.mailConnected ?? state.mailConnected })),
  arrive: () => {
    const { shown } = get();
    set({ shown: null, fresh: false });
    shown?.();
  },
}));

// The title can carry the names and the tone: a change to them, made anywhere, drops it.
onMemoryEvent((event) => {
  if (event.type === "personalization.updated") useNewChatStore.setState({ last: null, fresh: false });
});
