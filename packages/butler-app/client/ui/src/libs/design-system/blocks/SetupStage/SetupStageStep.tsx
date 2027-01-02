import { useEffect, type HTMLAttributes, type ReactNode } from "react";
import { Button } from "../../components/Button";
import { ButtonContainer } from "../../components/ButtonContainer";
import { ArrowLeft } from "../../components/Icons";
import { Typo } from "../../components/Typo";
import type { DsBaseProps } from "../../lib/dsProps";
import { dsClass } from "../../lib/internal";
import { cn } from "../../lib/utils";
import { SetupStageSpoken } from "./SetupStageSpoken";
import styles from "./SetupStage.module.css";

export interface SetupStageStepProps extends Omit<DsBaseProps<HTMLAttributes<HTMLDivElement>>, "title"> {
  title: ReactNode;
  /** With it the title takes focus when the step mounts and when `contentKey` changes. */
  titleId?: string;
  /** `greeting`: the largest title (first and last screen). */
  size?: "greeting" | "question";
  description?: ReactNode;
  /** The answers. */
  children?: ReactNode;
  onBack?: () => void;
  /** Label of the back button; required with `onBack`. */
  backLabel?: string;
  /** Quiet content between Back and the actions. */
  footerStart?: ReactNode;
  /** At most one row of buttons. */
  actions?: ReactNode;
  contentKey?: string;
  /**
   * What Butler would say for each answer, in the description's place and a little larger. All lines hold the space,
   * so picking moves nothing. Screen readers hear a line when `spokenAt` changes, not when its text changes.
   */
  spoken?: string[];
  spokenAt?: number;
}

/** One question: a large title, an optional line, the answers and at most one row of actions. */
export function SetupStageStep({
  title, titleId, size = "question", description, children, onBack, backLabel, footerStart, actions, contentKey, spoken, spokenAt = 0, className, ...props
}: SetupStageStepProps) {
  useEffect(() => {
    if (titleId) document.getElementById(titleId)?.focus({ preventScroll: true });
  }, [contentKey, titleId]);
  return (
    <div {...props} className={cn(styles.step, className)} data-setup-rows="" data-test-class="setup-wizard-content">
      <div className={styles.copy} data-setup-rows="">
        <Typo.H1 as="h1" className={dsClass(styles.title)} data-size={size} data-slot="setup-stage-title" id={titleId} tabIndex={-1}>{title}</Typo.H1>
        {spoken ? <SetupStageSpoken at={spokenAt} lines={spoken} /> : null}
        {description ? <Typo.Body className={dsClass(styles.description)} tone="secondary">{description}</Typo.Body> : null}
      </div>
      {children}
      {onBack || footerStart || actions ? (
        <div className={styles.footer}>
          {onBack ? <Button iconStart={<ArrowLeft size="md" />} size="lg" text={backLabel} type="button" variant="ghost" onClick={onBack} /> : null}
          <div className={styles.footerStart}>{footerStart}</div>
          {actions ? <ButtonContainer justify="end" size="lg">{actions}</ButtonContainer> : null}
        </div>
      ) : null}
    </div>
  );
}
