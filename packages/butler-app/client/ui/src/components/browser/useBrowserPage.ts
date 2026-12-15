import { useEffect, useRef, useState } from "react";
import { browserCall, connectBrowser, type BrowserTab } from "./browserBridge";

/** Keep the still painted before detaching the native page for an App overlay. */
export function useBrowserPage(tab?: BrowserTab) {
  const generation = useRef(0);
  const [still, setStill] = useState<{ id: string; src: string }>();
  useEffect(() => {
    connectBrowser();
    void browserCall("open");
    return () => { generation.current += 1; void browserCall("hide"); };
  }, []);
  const covered = async (value: boolean, stillShown?: () => Promise<void>) => {
    const revision = ++generation.current;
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
        setStill({ id: tab.id, src });
        if (decoded) await stillShown?.();
      }
    }
    if (revision === generation.current) await browserCall("covered", { id: tab.id, value });
  };
  return { stillSrc: still?.id === tab?.id ? still?.src : undefined, covered };
}
