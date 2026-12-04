import { useEffect, useRef, useState, type ReactNode, type SyntheticEvent } from "react";
import { signedUrlExpiry } from "@/app/messageFileUrls.ts";
import type { SessionArtifactSummary } from "@/app/types.ts";
import { ArtifactPreviewAudio, ArtifactPreviewVideo, Stack } from "@/butler-ds";
import type { RefreshFileUrls } from "@/hooks/useMessageFileSource.ts";
import { artifactUrl } from "./artifactDisplay";

function sourceExpired(source: string): boolean {
  const url = new URL(source, window.location.href);
  const expiry = signedUrlExpiry(url.pathname + url.search);
  return expiry !== undefined && expiry * 1000 <= Date.now();
}

export function ArtifactMedia({ mode, src, artifact, refreshFileUrls, fallback }: {
  mode: "video" | "audio";
  src: string;
  artifact: SessionArtifactSummary;
  refreshFileUrls?: RefreshFileUrls;
  fallback: ReactNode;
}) {
  const [source, setSource] = useState(src);
  const [failed, setFailed] = useState<string | undefined>(undefined);
  const retried = useRef(false);
  const renewing = useRef(false);
  const resume = useRef<{ time: number; playing: boolean } | null>(null);
  const ref = useRef<HTMLMediaElement>(null);

  useEffect(() => window.butlerApp?.onWindowClosedToTray?.(() => {
    ref.current?.pause();
    if (resume.current) resume.current.playing = false;
  }), []);

  if (failed !== undefined && failed !== src) {
    setFailed(undefined);
    setSource(src);
  }
  if (failed !== undefined) return fallback;

  async function renewIfExpired(event: SyntheticEvent<HTMLMediaElement>) {
    if (renewing.current || !sourceExpired(source)) return;
    renewing.current = true;
    resume.current ??= { time: event.currentTarget.currentTime, playing: !event.currentTarget.paused };
    await refreshFileUrls?.().catch(() => {});
    const next = artifactUrl(artifact);
    if (next && next !== source) setSource(next);
    else resume.current = null;
    renewing.current = false;
  }

  async function onError(event: SyntheticEvent<HTMLMediaElement>) {
    const { currentTime: time, paused } = event.currentTarget;
    resume.current ??= { time, playing: !paused };
    if (!sourceExpired(source) && retried.current) {
      resume.current = null;
      setFailed(source);
      return;
    }
    retried.current = true;
    try {
      await refreshFileUrls?.();
    } catch {
      // A refresh may already have supplied a new URL.
    }
    const next = artifactUrl(artifact);
    if (next && next !== source) setSource(next);
    else {
      resume.current = null;
      setFailed(source);
    }
  }
  function onLoadedMetadata(event: SyntheticEvent<HTMLMediaElement>) {
    if (!resume.current) return;
    const element = event.currentTarget;
    element.currentTime = resume.current.time;
    if (resume.current.playing) void element.play().catch(() => {});
    resume.current = null;
  }

  const props = {
    ref,
    src: source,
    title: artifact.title,
    "aria-label": artifact.title,
    onPlay: (event: SyntheticEvent<HTMLMediaElement>) => void renewIfExpired(event),
    onSeeking: (event: SyntheticEvent<HTMLMediaElement>) => void renewIfExpired(event),
    onWaiting: (event: SyntheticEvent<HTMLMediaElement>) => void renewIfExpired(event),
    onError,
    onLoadedMetadata,
  };
  return mode === "video" ? (
    <Stack align="row" justify="center" cross="start"><ArtifactPreviewVideo {...props} /></Stack>
  ) : <ArtifactPreviewAudio {...props} />;
}
