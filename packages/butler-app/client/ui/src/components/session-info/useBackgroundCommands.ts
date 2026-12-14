import { useCallback, useSyncExternalStore } from "react";
import { backgroundCommandsSnapshot, observeBackgroundCommands } from "@/app/backgroundCommands.ts";
import { isServerBackedSessionId } from "@/app/sessionIds.ts";

export function useBackgroundCommands(sessionId: string) {
  const subscribe = useCallback((listener: () => void) => isServerBackedSessionId(sessionId)
    ? observeBackgroundCommands(sessionId, listener) : () => {}, [sessionId]);
  const snapshot = useCallback(() => backgroundCommandsSnapshot(sessionId), [sessionId]);
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}
