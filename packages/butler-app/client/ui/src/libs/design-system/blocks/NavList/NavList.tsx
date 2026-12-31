import type { MouseEvent, ReactNode } from "react";
import { Clickable } from "../../components/Clickable";
import { Plus } from "../../components/Icons";
import { dsClass } from "../../lib/internal";
import { cn } from "../../lib/utils";
import rowStyles from "../NavRow/NavRow.module.css";
import styles from "./NavList.module.css";

export interface NavListRowProps {
  title: string;
  /** The quiet second line: a preview, a status, a plan. */
  detail?: ReactNode;
  /** Before the title, in the icon column (NavListStatus); an empty one keeps the column. */
  mark?: ReactNode;
  /** Right after the title (an avatar). */
  adornment?: ReactNode;
  /** NavListSections it is inside of. */
  indent?: number;
  active?: boolean;
  /** Not seen yet: a dot in the leading gutter, named by this text. */
  unread?: string;
  /** What the mark says, for assistive technology. */
  description?: string;
  /** Trailing NavRowSwap: a time or status at rest, the row menu on hover. */
  actions?: ReactNode;
  onClick?: () => void;
  onContextMenu?: (event: MouseEvent) => void;
  dataTestClass?: string;
}

/** A row of a list column: one line, two with a `detail`. */
export function NavListRow({ title, detail, mark, adornment, indent = 0, active = false, unread, description, actions, onClick, onContextMenu, dataTestClass }: NavListRowProps) {
  return (
    <Clickable
      className={dsClass(cn(rowStyles.row, rowStyles.interactive, active && rowStyles.active, styles.row))}
      data-size="lg"
      data-indent={Math.min(indent, 3) || undefined}
      data-marked={mark ? "true" : undefined}
      data-test-class={dataTestClass}
      aria-label={title}
      aria-description={[description, unread].filter(Boolean).join(", ") || undefined}
      aria-current={active ? "page" : undefined}
      onClick={onClick}
      onContextMenu={onContextMenu}
    >
      {mark ? <span className={styles.mark}>{mark}</span> : null}
      {unread ? <span className={styles.dot} data-slot="unread-dot" aria-hidden="true" /> : null}
      <span className={styles.first}>
        <span className={styles.title} data-slot="nav-list-title">{title}</span>
        {adornment}
        {actions ? <span className={styles.end}>{actions}</span> : null}
      </span>
      {detail ? <span className={styles.detail}>{detail}</span> : null}
    </Clickable>
  );
}

/** A quiet label over a run of rows (a day, favorites). */
export function NavListHeading({ children }: { children: string }) {
  return <h3 className={styles.heading}>{children}</h3>;
}

/** A kind of thing the list holds (its works, its conversations), named over its rows and sections. `actions`: how to add one. */
export function NavListGroup({ title, actions, children }: { title: string; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className={styles.group} aria-label={title}>
      <div className={styles.groupTitle}><h3>{title}</h3>{actions}</div>
      {children}
    </section>
  );
}

/** The one row of an empty group or section: adds its first. */
export function NavListAdd({ label, indent = 0, onClick, disabled }: { label: string; indent?: number; onClick: () => void; disabled?: boolean }) {
  return (
    <Clickable className={dsClass(cn(rowStyles.row, rowStyles.interactive, styles.add))} data-size="add" data-indent={indent || undefined} disabled={disabled} onClick={onClick}>
      <span className={styles.icon}><Plus /></span>
      {label}
    </Clickable>
  );
}

/** Waiting for the person: the one filled mark in a list. */
export function NavAttentionBadge({ children, label }: { children: string; label?: string }) {
  return <span className={styles.attention} role="status" aria-label={label}>{children}</span>;
}
