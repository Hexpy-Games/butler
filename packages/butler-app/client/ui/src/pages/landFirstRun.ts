import { flushSync } from "react-dom";
import { landFromSetup } from "@/butler-ds";
import { api } from "@/app/api.ts";
import { useButlerStore } from "@/app/store.ts";
import type { SessionView } from "@/app/types.ts";
import butlerMarkDarkSrc from "@/assets/butler-mark-white.png";
import butlerMarkLightSrc from "@/assets/butler-mark.png";
import { useNewChatStore } from "@/stores/newChatStore.ts";

/**
 * Leaves the first run for the 버틀러 conversation as one movement. The conversation is read first, so no loading
 * state is ever where the movement ends; it starts once the title and suggestions are on screen. The new screen's mark
 * is decoded first: one still decoding leaves a frame without it. `leave` removes the setup.
 */
export async function landFirstRun(leave: () => void): Promise<void> {
  const enter = () => {
    useButlerStore.getState().openSession("general");
    leave();
  };
  const marks = [butlerMarkLightSrc, butlerMarkDarkSrc].map((src) => Object.assign(new Image(), { src }));
  // A failed decode never stops the landing.
  const decoded = Promise.allSettled(marks.map((mark) => mark.decode()));
  try {
    const [view] = await Promise.all([api<SessionView>("/session-view?session_id=general"), decoded]);
    useButlerStore.getState().setSessionView(view);
  } catch {
    // Nothing to move to yet: open it without the movement and let it load, and report, as any chat does.
    enter();
    return;
  }
  await landFromSetup(() => new Promise<void>((resolve) => {
    useNewChatStore.setState({ shown: resolve });
    flushSync(enter);
  })).catch(enter);
  // Held until here, so the decoded images are not dropped before the new screen uses them.
  marks.length = 0;
}
