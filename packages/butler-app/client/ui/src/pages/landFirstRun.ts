import { flushSync } from "react-dom";
import { landFromSetup } from "@/butler-ds";
import { api } from "@/app/api.ts";
import { useButlerStore } from "@/app/store.ts";
import type { SessionView } from "@/app/types.ts";
import { useNewChatStore } from "@/stores/newChatStore.ts";

/**
 * Leaves the first run for the 버틀러 conversation as one movement. The conversation is read first, so no loading
 * state is ever where the movement ends; it starts once the title and suggestions are on screen. `leave` removes the
 * setup.
 */
export async function landFirstRun(leave: () => void): Promise<void> {
  const enter = () => {
    useButlerStore.getState().openSession("general");
    leave();
  };
  try {
    useButlerStore.getState().setSessionView(await api<SessionView>("/session-view?session_id=general"));
  } catch {
    // Nothing to move to yet: open it without the movement and let it load, and report, as any chat does.
    enter();
    return;
  }
  await landFromSetup(() => new Promise<void>((resolve) => {
    useNewChatStore.setState({ shown: resolve });
    flushSync(enter);
  })).catch(enter);
}
