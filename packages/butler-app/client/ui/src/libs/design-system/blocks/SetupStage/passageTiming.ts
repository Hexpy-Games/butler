import { motionDuration } from "../../lib/motion";

/** The old text has left: its leave, plus the wait of the picked answer. */
export const textGoneMs = () => motionDuration("base") + motionDuration("fast");

/** The last row has arrived: the old text gone, two staggers, then its own rise. */
const arrivedMs = () => textGoneMs() + 2 * motionDuration("stagger-intro") + motionDuration("deliberate");

/**
 * Calls `end` once a passage's arriving animations are over; returns the cancel. Counted from the next frame, where
 * they start: counted from the commit it would cut the last frame of the last row.
 */
export function afterArrival(end: () => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const frame = requestAnimationFrame(() => {
    timer = setTimeout(end, arrivedMs());
  });
  return () => {
    cancelAnimationFrame(frame);
    clearTimeout(timer);
  };
}
