import type { HTMLAttributes, ReactNode } from "react";
import { Typo } from "../../components/Typo";
import type { DsBaseProps } from "../../lib/dsProps";
import { dsClass } from "../../lib/internal";
import { cn } from "../../lib/utils";
import styles from "./SetupFacts.module.css";

export interface SetupFact {
  /** Unique within the list. */
  label: string;
  value: ReactNode;
}

export interface SetupFactsProps extends DsBaseProps<HTMLAttributes<HTMLDivElement>> {
  facts: SetupFact[];
}

/** What was decided, in the place and shape the new-chat suggestions take next. */
export function SetupFacts({ facts, className, ...props }: SetupFactsProps) {
  return (
    <div {...props} className={cn(styles.frame, className)} data-slot="setup-facts">
      <dl className={styles.facts} data-count={facts.length}>
        {facts.map(({ label, value }) => (
          <div className={styles.fact} key={label}>
            <dt><Typo.Caption tone="tertiary">{label}</Typo.Caption></dt>
            <dd><Typo.H5 as="span" className={dsClass(styles.value)}>{value}</Typo.H5></dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
