import { startDocumentTransition } from "../../lib/motion";

/** Only the latest landing takes the attribute off. */
let latest = 0;

/**
 * Leaves the setup as one movement: the mark glides to its place in the next screen, the title hands over, the rest
 * of the app arrives around them.
 *
 * `update` changes the app. The transition waits for its promise, so resolve it when the next screen is in place,
 * and soon: the browser drops a transition whose update takes seconds. The returned promise is `update`'s result
 * (a throw rejects it): the caller handles a failure. Without view transitions, or under reduced motion, `update`
 * just runs.
 */
export function landFromSetup(update: () => void | Promise<void>): Promise<void> {
  const transition = startDocumentTransition(update);
  if (!transition) return new Promise<void>((resolve) => resolve(update()));
  // The old screen is captured on the next frame, with this already set.
  const root = document.documentElement;
  root.dataset.setupLanding = "true";
  const call = ++latest;
  const clear = () => {
    if (call === latest) delete root.dataset.setupLanding;
  };
  // A skipped transition rejects `ready`; a failed update rejects `finished` too.
  void transition.ready.catch(clear);
  void transition.finished.then(clear, clear);
  return transition.updateCallbackDone;
}
