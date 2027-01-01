import { Children, useLayoutEffect, useRef, type HTMLAttributes, type KeyboardEvent, type ReactNode } from "react";
import { Typo } from "../../components/Typo";
import type { DsBaseProps } from "../../lib/dsProps";
import { cn } from "../../lib/utils";
import styles from "./SetupAnswers.module.css";

export interface SetupAnswersProps extends DsBaseProps<HTMLAttributes<HTMLDivElement>> {
  children: ReactNode;
  columns: 2 | 3 | 4;
  /** Checkbox answers; without it the answers are one radio group. */
  multiple?: boolean;
  /** Short names only: smaller cards, two a row on a narrow window. */
  dense?: boolean;
  labelledBy?: string;
  label?: string;
}

const radiosIn = (group: HTMLElement) => Array.from(group.querySelectorAll<HTMLElement>('[role="radio"]'));

const ARROW_STEPS: Record<string, number> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };

/** Arrow keys move focus among the radios and never pick. */
function moveFocus(event: KeyboardEvent<HTMLDivElement>) {
  const step = ARROW_STEPS[event.key];
  if (!step || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  const radios = radiosIn(event.currentTarget);
  const at = radios.indexOf(event.target as HTMLElement);
  if (at < 0) return;
  event.preventDefault();
  radios[(at + step + radios.length) % radios.length]?.focus();
}

/** The answers under a stage question, side by side like the new-chat cards, one column on a narrow window. */
export function SetupAnswers({ children, columns, multiple, dense, labelledBy, label, className, onKeyDown, ...props }: SetupAnswersProps) {
  const group = useRef<HTMLDivElement>(null);
  // One tab stop for a radio group: the picked answer, else the first.
  useLayoutEffect(() => {
    if (multiple || !group.current) return;
    const radios = radiosIn(group.current);
    const stop = radios.find((radio) => radio.getAttribute("aria-checked") === "true") ?? radios[0];
    for (const radio of radios) radio.tabIndex = radio === stop ? 0 : -1;
  });
  return (
    <div className={cn(styles.frame, className)}>
      <div
        {...props}
        aria-label={label}
        aria-labelledby={labelledBy}
        className={styles.answers}
        data-columns={columns}
        data-dense={dense ? "true" : undefined}
        ref={group}
        role={multiple ? "group" : "radiogroup"}
        onKeyDown={(event) => {
          onKeyDown?.(event);
          if (!multiple && !event.defaultPrevented) moveFocus(event);
        }}
      >
        {Children.toArray(children)}
      </div>
    </div>
  );
}

export interface SetupAnswerGroupProps extends Omit<DsBaseProps<HTMLAttributes<HTMLDivElement>>, "title"> {
  title: string;
  /** Id of the heading, for the answers' `labelledBy`. */
  id: string;
}

/** Two small questions on one screen: a heading above its own answers. */
export function SetupAnswerGroup({ title, id, children, className, ...props }: SetupAnswerGroupProps) {
  return (
    <div {...props} className={cn(styles.group, className)}>
      <Typo.H5 as="h2" id={id}>{title}</Typo.H5>
      {children}
    </div>
  );
}
