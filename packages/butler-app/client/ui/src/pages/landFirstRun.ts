import { flushSync } from "react-dom";
import { landFromSetup } from "@/butler-ds";
import { useNewChatStore } from "@/stores/newChatStore.ts";

/**
 * Leaves the first run as one movement. `update` opens the new chat and removes the setup; the movement starts once
 * that chat shows its title and suggestions.
 */
export function landFirstRun(update: () => void): void {
  void landFromSetup(() => new Promise<void>((resolve) => {
    useNewChatStore.setState({ shown: resolve });
    flushSync(update);
  })).catch(update);
}
