import { useRef, useState, type ReactNode, type SyntheticEvent } from "react";
import type { SessionArtifactSummary } from "@/app/types.ts";
import { ArtifactPreviewAudio, ArtifactPreviewVideo, Stack } from "@/butler-ds";
import type { RefreshFileUrls } from "@/hooks/useMessageFileSource.ts";
import { artifactUrl } from "./artifactDisplay";

export function ArtifactMedia({ mode, src, artifact, refreshFileUrls, fallback }: {
  mode: "video" | "audio";
  src: string;
  artifact: SessionArtifactSummary;
  refreshFileUrls?: RefreshFileUrls;
  fallback: ReactNode;
}) {
  const [source, setSource] = useState(src);
  const [failed, setFailed] = useState(false);
  const resume = useRef<{ time: number; playing: boolean } | null>(null);

  if (failed) return fallback;

  async function onError(event: SyntheticEvent<HTMLMediaElement>) {
    if (resume.current) {
      setFailed(true);
      return;
    }
    const element = event.currentTarget;
    resume.current = { time: element.currentTime, playing: !element.paused };
    try {
      await refreshFileUrls?.();
    } catch {
      setFailed(true);
      return;
    }
    const next = artifactUrl(artifact);
    if (next && next !== source) setSource(next);
    else setFailed(true);
  }

  function onLoadedMetadata(event: SyntheticEvent<HTMLMediaElement>) {
    if (!resume.current) return;
    const element = event.currentTarget;
    element.currentTime = resume.current.time;
    if (resume.current.playing) void element.play().catch(() => {});
  }

  function onTimeUpdate(event: SyntheticEvent<HTMLMediaElement>) {
    if (resume.current && event.currentTarget.currentTime > resume.current.time) {
      resume.current = null;
    }
  }

  const props = {
    src: source,
    title: artifact.title,
    "aria-label": artifact.title,
    onError,
    onLoadedMetadata,
    onTimeUpdate,
  };
  return mode === "video" ? (
    <Stack align="row" justify="center" cross="start"><ArtifactPreviewVideo {...props} /></Stack>
  ) : <ArtifactPreviewAudio {...props} />;
}
