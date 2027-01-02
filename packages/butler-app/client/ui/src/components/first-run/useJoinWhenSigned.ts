import { useEffect, useRef } from "react";
import type { FirstRunProviderCardId } from "@/app/setupProviders.ts";
import type { FirstRunFlow } from "./useFirstRunFlow";

/** First run: once signed in, connect by itself, once per visit to the screen. */
export function useJoinWhenSigned(flow: FirstRunFlow, cardId: FirstRunProviderCardId, signed: boolean, connect: () => void) {
  const joined = useRef(false);
  useEffect(() => {
    if (flow.mode !== "first-run" || !signed || joined.current || flow.commit.connected?.cardId === cardId || flow.commit.pending) return;
    joined.current = true;
    connect();
  }, [signed]);
}
