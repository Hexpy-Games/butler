import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { readNewChat, type NewChat } from "@/app/newChat.ts";
import { useNewChatStore } from "@/stores/newChatStore.ts";

/** `live` marks an answer read by this view; a remembered one keeps no time of its own. */
type Shown = NewChat & { key: string; live: boolean };

/**
 * The new chat's title and cards; null until there is something to show. What is shown stays for this new chat: a
 * newer answer is only remembered, for the next one.
 */
export function useNewChat({ general, projectId, language }: {
  general: boolean;
  projectId: string | undefined;
  language: string;
}): Shown | null {
  const target = general ? "" : projectId;
  const key = target === undefined ? null : `${target}:${language}`;
  const remembered = (): Shown | null => {
    const { last, fresh, mailConnected } = useNewChatStore.getState();
    if (!general || !key || last?.language !== language || (!last.briefing && !fresh)) return null;
    return { ...last, mailConnected: mailConnected ?? last.mailConnected, key, live: false };
  };
  const [read, setRead] = useState<Shown | null>(remembered);
  /** The landing's answer is not asked for again. */
  const landed = useRef(useNewChatStore.getState().fresh && read ? key : null);
  let current = read?.key === key ? read : null;
  if (!current) {
    current = remembered();
    // Held from its first render, so a newer answer stored meanwhile does not replace it.
    if (current) setRead(current);
  }

  useEffect(() => {
    if (!key) return undefined;
    if (landed.current === key) {
      landed.current = null;
      return undefined;
    }
    let cancelled = false;
    readNewChat(general ? undefined : projectId).then((next) => {
      if (cancelled) return;
      setRead((shown) => shown?.key === key ? shown : { ...next, key, live: true });
      if (general) useNewChatStore.getState().remember({ ...next, language });
    }).catch(() => {
      // Nothing on screen yet: the fixed title and cards take its place.
      if (!cancelled) setRead((shown) => shown?.key === key ? shown : { key, live: false, briefing: null, mailConnected: null });
    });
    return () => { cancelled = true; };
  }, [key]);

  useLayoutEffect(() => {
    const { shown, fresh } = useNewChatStore.getState();
    if (!current || (!shown && !fresh)) return;
    useNewChatStore.setState({ shown: null, fresh: false });
    shown?.();
  }, [Boolean(current)]);

  return current;
}
