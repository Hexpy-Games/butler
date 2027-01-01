import { useEffect } from "react";
import { readNewChat } from "@/app/newChat.ts";
import { useNewChatStore } from "@/stores/newChatStore.ts";

/** Reads Butler's first screen while the last setup screen shows, so the landing arrives with it. */
export function useLandingRead(wanted: boolean, language: string) {
  useEffect(() => {
    if (!wanted) return undefined;
    let cancelled = false;
    const keep = (next: Awaited<ReturnType<typeof readNewChat>>) => {
      if (!cancelled) useNewChatStore.getState().remember({ ...next, language }, true);
    };
    readNewChat().then(keep).catch(() => keep({ briefing: null, mailConnected: null }));
    return () => { cancelled = true; };
  }, [wanted, language]);
}
