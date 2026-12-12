import { createContext, useContext } from "react";
import { router } from "expo-router";

export type ChatSelection = {
  id?: string; // Undefined for a new chat.
  title: string;
  text?: string;
  computer_id?: string;
  computer_name?: string;
  project?: string;
  group?: string;
};

export const ChatSelectionContext = createContext<{ selected: ChatSelection | null; select(s: ChatSelection): void } | null>(null);

export function pushChat({ id, title, computer_id, computer_name, text, project, group }: ChatSelection): void {
  if (id !== undefined) {
    router.push({ pathname: "/chat/[id]", params: {
      id, title,
      ...(computer_id !== undefined ? { computer_id } : {}),
      ...(computer_name !== undefined ? { computer_name } : {}),
      ...(text !== undefined ? { text } : {}),
    } });
  } else {
    router.push({ pathname: "/chat/new", params: {
      ...(project ? { project } : {}),
      ...(group ? { group } : {}),
    } });
  }
}

export function useOpenChat(): (s: ChatSelection) => void {
  return useContext(ChatSelectionContext)?.select ?? pushChat;
}

export function useSelectedChatId(): string | undefined {
  return useContext(ChatSelectionContext)?.selected?.id;
}
