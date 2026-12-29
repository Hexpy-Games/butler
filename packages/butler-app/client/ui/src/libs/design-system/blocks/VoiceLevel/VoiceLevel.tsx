import { type CanvasHTMLAttributes, useEffect, useRef } from "react";
import type { DsBaseProps } from "../../lib/dsProps";
import { dsClass } from "../../lib/internal";
import { useReducedMotion } from "../../lib/useReducedMotion";
import styles from "./VoiceLevel.module.css";
import { startVoiceLevel } from "./voiceLevelLoop";

export interface VoiceLevelProps extends DsBaseProps<CanvasHTMLAttributes<HTMLCanvasElement>> {
  /** Audio levels from 0 to 1, newest last. While `live`, append to the same array. */
  levels: readonly number[];
  /** Scrolls at the display's refresh rate as levels are appended. */
  live?: boolean;
}

export function VoiceLevel({ levels, live = false, className, ...props }: VoiceLevelProps) {
  const ref = useRef<HTMLCanvasElement>(null);
  const reduced = useReducedMotion();
  useEffect(() => {
    const canvas = ref.current!;
    return startVoiceLevel(canvas, { levels, live, reduced });
  }, [levels, live, reduced]);
  return <canvas {...props} ref={ref} className={dsClass(styles.level, className)} aria-hidden="true" />;
}
