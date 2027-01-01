import { startDocumentTransition } from "../../lib/motion";

const ignore = () => undefined;

/**
 * Leaves the setup as one movement: the mark glides to its place in the next screen, the title hands over, the rest
 * of the app arrives around them.
 *
 * `update` changes the app. The transition waits for its promise, so resolve it when the next screen is in place,
 * and soon: the browser drops a transition whose update takes seconds. A rejection is the caller's to report.
 * Without view transitions, or under reduced motion, `update` just runs.
 */
export function landFromSetup(update: () => void | Promise<void>): void {
  const transition = startDocumentTransition(update);
  if (!transition) {
    void Promise.resolve(update()).catch(ignore);
    return;
  }
  // The old screen is captured on the next frame, with this already set.
  const root = document.documentElement;
  root.dataset.setupLanding = "true";
  void transition.ready.catch(ignore);
  void transition.updateCallbackDone.catch(ignore);
  void transition.finished.catch(ignore).finally(() => { delete root.dataset.setupLanding; });
}
