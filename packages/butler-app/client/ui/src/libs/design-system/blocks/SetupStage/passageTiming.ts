import { motionDuration } from "../../lib/motion";

/** The old text has left: its leave, plus the wait of the picked answer. */
export const textGoneMs = () => motionDuration("base") + motionDuration("fast");

/** The last row has arrived: the old text gone, two staggers, then its own rise. */
const arrivedMs = () => textGoneMs() + 2 * motionDuration("stagger-intro") + motionDuration("deliberate");

/** The last row is on its way in: the question can be seen. */
const seenMs = () => textGoneMs() + 2 * motionDuration("stagger-intro") + motionDuration("fast");

/**
 * Calls `seen` once the arriving question can be seen and `arrived` once its animations are over; returns the one
 * cancel of both. Counted from the next frame, where the animations start: counted from the commit it would cut the
 * last frame of the last row.
 */
export function scheduleArrival(seen: () => void, arrived: () => void): () => void {
  let timers: ReturnType<typeof setTimeout>[] = [];
  const frame = requestAnimationFrame(() => {
    timers = [setTimeout(seen, seenMs()), setTimeout(arrived, arrivedMs())];
  });
  return () => {
    cancelAnimationFrame(frame);
    timers.forEach(clearTimeout);
  };
}
