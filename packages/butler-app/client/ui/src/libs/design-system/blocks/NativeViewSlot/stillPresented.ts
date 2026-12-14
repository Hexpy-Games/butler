/** Settles once a still inside `frame` has painted, or once nothing in `frame` can be seen. */
export function stillPresented(frame: HTMLElement, signal: AbortSignal): Promise<void> {
  if (signal.aborted || document.visibilityState === "hidden"
    || typeof PerformanceObserver === "undefined" || !PerformanceObserver.supportedEntryTypes?.includes("element")
    || typeof IntersectionObserver === "undefined") return Promise.resolve();

  return new Promise<void>((resolve) => {
    let settled = false;
    function done() {
      if (settled) return;
      settled = true;
      observer.disconnect();
      intersection.disconnect();
      document.removeEventListener("visibilitychange", onVisibilityChange);
      signal.removeEventListener("abort", done);
      resolve();
    }
    function onVisibilityChange() {
      if (document.visibilityState === "hidden") done();
    }
    const observer = new PerformanceObserver((list) => {
      const entries = list.getEntries() as (PerformanceEntry & { element?: Element | null })[];
      if (entries.some((entry) => entry.element != null && frame.contains(entry.element))) done();
    });
    const intersection = new IntersectionObserver((entries) => {
      if (entries.some(({ intersectionRect }) => intersectionRect.width * intersectionRect.height === 0)) done();
    });
    observer.observe({ type: "element", buffered: false });
    intersection.observe(frame);
    document.addEventListener("visibilitychange", onVisibilityChange);
    signal.addEventListener("abort", done);
  });
}
