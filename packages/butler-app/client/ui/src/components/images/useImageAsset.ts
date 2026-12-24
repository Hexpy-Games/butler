import { useEffect, useState } from "react";
import { getImageMeta, type ImageAsset } from "./imageApi";

/** Fetch only on identity changes; a failed or expired load can ask for fresh signing. */
export function useImageAsset(id?: string) {
  const [asset, setAsset] = useState<ImageAsset>();
  const [revision, setRevision] = useState(0);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const controller = new AbortController(); setAsset(undefined); setFailed(false);
    if (id) void getImageMeta(id, controller.signal).then(setAsset, () => { if (!controller.signal.aborted) setFailed(true); });
    return () => controller.abort();
  }, [id, revision]);
  return { asset: asset?.id === id ? asset : undefined, failed, refresh: () => setRevision(n => n + 1) };
}
