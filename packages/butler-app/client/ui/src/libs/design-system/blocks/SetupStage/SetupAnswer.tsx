import type { HTMLAttributes, ReactNode } from "react";
import { Clickable } from "../../components/Clickable";
import { Typo } from "../../components/Typo";
import type { DsBaseProps } from "../../lib/dsProps";
import { dsClass } from "../../lib/internal";
import { CheckIndicator } from "../CheckCard/CheckIndicator";
import styles from "./SetupAnswers.module.css";

export interface SetupAnswerProps extends Omit<DsBaseProps<HTMLAttributes<HTMLDivElement>>, "title" | "onClick" | "children"> {
  icon?: ReactNode;
  title: string;
  description?: ReactNode;
  selected?: boolean;
  /** A checkbox answer; match the group's `multiple`. */
  multiple?: boolean;
  /** Stays focusable and never picks; `meta` says why. */
  disabled?: boolean;
  /** A short word at the card's top end ("Coming soon"). */
  meta?: string;
  onClick: () => void;
}

/** One answer card of `SetupAnswers`. */
export function SetupAnswer({ icon, title, description, selected = false, multiple = false, disabled = false, meta, onClick, className, ...props }: SetupAnswerProps) {
  return (
    <Clickable
      {...props}
      aria-checked={selected}
      aria-disabled={disabled || undefined}
      className={dsClass(styles.answer, className)}
      data-answer=""
      data-disabled={disabled ? "true" : undefined}
      data-lingers={selected && !multiple ? "true" : undefined}
      data-picked={selected ? "true" : undefined}
      data-plain={description || icon ? undefined : "true"}
      role={multiple ? "checkbox" : "radio"}
      stretch
      onClick={() => { if (!disabled) onClick(); }}
    >
      {icon || meta ? (
        <span className={styles.top}>
          <span aria-hidden="true">{icon}</span>
          {meta ? <Typo.Caption tone="tertiary">{meta}</Typo.Caption> : null}
        </span>
      ) : null}
      <span className={styles.text}>
        <Typo.H5 as="span" className={dsClass(styles.title)}>{title}</Typo.H5>
        {description ? <Typo.Body as="span" className={dsClass(styles.description)}>{description}</Typo.Body> : null}
      </span>
      {multiple ? <span className={styles.check}><CheckIndicator checked={selected} /></span> : null}
    </Clickable>
  );
}
