/** m:ss, or h:mm:ss from an hour; a missing or negative time is 0:00. */
export function mediaTime(seconds: number): string {
  const whole = Number.isFinite(seconds) && seconds >= 0 ? Math.floor(seconds) : 0;
  const hours = Math.floor(whole / 3600);
  const minutes = String(Math.floor(whole / 60) % 60);
  const remainder = String(whole % 60).padStart(2, "0");
  return hours ? `${hours}:${minutes.padStart(2, "0")}:${remainder}` : `${minutes}:${remainder}`;
}

/** Skipping never goes before the start or past the end. */
export function skipTarget(position: number, delta: number, duration: number): number {
  return Math.min(Math.max(position + delta, 0), Math.max(duration, 0));
}

/** Display only. 0 while the length is unknown. */
export function mediaProgress(position: number, duration: number): number {
  return duration > 0 ? Math.min(100, Math.max(0, position / duration * 100)) : 0;
}
