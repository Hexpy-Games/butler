import type { DsBaseProps } from "../../lib/dsProps";
import type {
  AudioHTMLAttributes,
  HTMLAttributes,
  IframeHTMLAttributes,
  ImgHTMLAttributes,
  ReactNode,
  VideoHTMLAttributes,
} from "react";
import { dsStyle } from "../../lib/internal";
import { cn } from "../../lib/utils";
import styles from "./ArtifactPreview.module.css";

export type ArtifactPreviewSurface = "card" | "page";

export interface ArtifactPreviewProps extends DsBaseProps<HTMLAttributes<HTMLDivElement>> {
  children: ReactNode;
  /**
   * `card` (default): a bordered box with its own scroll, for a preview inside a panel or dialog.
   * `page`: no box and no inner scroll; the content flows in the host's scroll as a reading page
   * (a docked file viewer). The host gives the reading insets.
   */
  surface?: ArtifactPreviewSurface;
  /**
   * With `surface="page"`: take the host's full height. A frame inside fills it edge to edge (square corners, no
   * minimum height) and scrolls itself; anything else (a loading line) keeps the 48px reading inset.
   */
  fill?: boolean;
}

export function ArtifactPreview({
  children,
  className,
  surface = "card",
  fill = false,
  ...props
}: ArtifactPreviewProps) {
  return (
    <div className={cn(styles.viewer, className)} data-surface={surface === "page" ? "page" : undefined} data-fill={surface === "page" && fill ? "" : undefined} {...props}>
      {children}
    </div>
  );
}

/** A preview image; with `onClick` (open in a viewer) it shows the zoom-in cursor. */
export function ArtifactPreviewImage({
  className,
  ...props
}: DsBaseProps<ImgHTMLAttributes<HTMLImageElement>>) {
  return <img className={cn(styles.image, className)} data-openable={props.onClick ? "true" : undefined} {...props} />;
}

export function ArtifactPreviewVideo({
  className,
  ...props
}: DsBaseProps<VideoHTMLAttributes<HTMLVideoElement>>) {
  return <video className={cn(styles.video, className)} controls playsInline preload="metadata" {...props} />;
}

export function ArtifactPreviewAudio({
  className,
  ...props
}: DsBaseProps<AudioHTMLAttributes<HTMLAudioElement>>) {
  return <audio className={cn(styles.audio, className)} controls preload="metadata" {...props} />;
}

export interface ArtifactPreviewFrameProps extends DsBaseProps<IframeHTMLAttributes<HTMLIFrameElement>> {
  /**
   * CSS pixel size of content that must show at its own size (a scrap's clipped part, a fixed-size page part).
   * The frame takes exactly this size; ArtifactPreview scrolls when it is larger than the preview.
   */
  intrinsicSize?: { width: number; height: number };
}

export function ArtifactPreviewFrame({
  className,
  intrinsicSize,
  ...props
}: ArtifactPreviewFrameProps) {
  return (
    <iframe
      className={cn(styles.frame, className)}
      data-intrinsic={intrinsicSize ? "" : undefined}
      style={intrinsicSize ? dsStyle({ width: `${intrinsicSize.width}px`, height: `${intrinsicSize.height}px` }) : undefined}
      {...props}
    />
  );
}

export function ArtifactPreviewPre({
  children,
  className,
  ...props
}: DsBaseProps<HTMLAttributes<HTMLPreElement>>) {
  return (
    <pre className={cn(styles.pre, className)} {...props}>
      {children}
    </pre>
  );
}
