import type { HTMLAttributes } from "react";
import type { DsBaseProps } from "../../lib/dsProps";
import { dsClass } from "../../lib/internal";
import styles from "./VoiceLevel.module.css";

export interface VoiceLevelProps extends DsBaseProps<HTMLAttributes<HTMLDivElement>> {
  /** Audio levels from 0 to 1, newest last. */
  levels: readonly number[];
}

export function VoiceLevel({ levels, className, ...props }: VoiceLevelProps) {
  return <div {...props} className={dsClass(styles.level, className)} aria-hidden="true">
    {Array.from({ length: 40 }, (_, index) => {
      const level = levels[levels.length - 40 + index] ?? 0;
      return <span key={index} style={{ transform: `scaleY(${0.12 + 0.88 * level})` }} />;
    })}
  </div>;
}
