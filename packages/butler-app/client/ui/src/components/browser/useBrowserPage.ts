import { useEffect, useRef, useState } from "react";
import { browserCall, connectBrowser, type BrowserTab } from "./browserBridge";

/** Keep the still painted before detaching the native page for an App overlay. */
export function useBrowserPage(tab?: BrowserTab) {
  const generation = useRef(0);
  const pending = useRef(0);
  const [still, setStill] = useState<{ id: string; src: string }>();
  useEffect(() => {
    connectBrowser();
    void browserCall("open");
    return () => { generation.current += 1; void browserCall("hide"); };
  }, []);
  const covered = async (value: boolean, stillShown?: () => Promise<void>) => {
    const revision = ++generation.current;
    pending.current = value ? revision : 0;
    if (!tab) return;
    if (value) {
      // Only this covering's decoded capture is shown, so stillShown settles on its paint.
      setStill(undefined);
      const src = await browserCall("still", { id: tab.id });
      if (revision !== generation.current) return;
      // Decoded first, so the still is ready to paint when it mounts.
      if (typeof src === "string") {
        const image = new Image();
        image.src = src;
        const decoded = await image.decode().then(() => true, () => false);
        if (revision !== generation.current) return;
        if (decoded) { setStill({ id: tab.id, src }); await stillShown?.(); }
      }
    }
    if (revision !== generation.current) return;
    pending.current = 0;
    await browserCall("covered", { id: tab.id, value });
  };
  // A native view cannot follow a moving slot: if the slot moves before the still is up, the view leaves the screen first.
  const bounds = (value: unknown) => {
    if (!tab) return;
    if (pending.current === generation.current && pending.current) { pending.current = 0; void browserCall("covered", { id: tab.id, value: true }); }
    void browserCall("bounds", { id: tab.id, value });
  };
  return { stillSrc: still?.id === tab?.id ? still?.src : undefined, covered, bounds };
}
