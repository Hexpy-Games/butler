import type { HTMLAttributes } from "react";
import type { DsBaseProps } from "../../lib/dsProps";
import { cn } from "../../lib/utils";
import styles from "./SetupStage.module.css";

export type SetupStageLineProps = DsBaseProps<HTMLAttributes<HTMLDivElement>>;

/** Two fields with their action on the same line; stacked on a narrow window. */
export function SetupStageLine({ className, ...props }: SetupStageLineProps) {
  return <div {...props} className={cn(styles.line, className)} />;
}

export interface SetupStageSheetProps extends DsBaseProps<HTMLAttributes<HTMLDivElement>> {
  /** `field`: the width of a single short field. */
  size?: "field";
}

/** Readable copy or a form on the open backdrop: narrower than the answers. */
export function SetupStageSheet({ size, className, ...props }: SetupStageSheetProps) {
  return <div {...props} className={cn(styles.sheet, className)} data-size={size} />;
}
