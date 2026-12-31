import type { MouseEvent, ReactNode, Ref } from "react";
import { Clickable } from "../../components/Clickable";
import { Collapsible } from "../../components/Collapsible";
import { ChevronDown, ChevronRight } from "../../components/Icons";
import { dsClass } from "../../lib/internal";
import { cn } from "../../lib/utils";
import rowStyles from "../NavRow/NavRow.module.css";
import styles from "./NavList.module.css";

export interface NavListSectionProps {
  icon: ReactNode;
  title: string;
  /** Sections it is inside of. */
  indent?: number;
  titleRef?: Ref<HTMLSpanElement>;
  expanded: boolean;
  /** Read after the title, e.g. that something inside is unread while it is folded. */
  description?: string;
  onToggle: () => void;
  /** Trailing NavRowSwap: a count or due date at rest, + and the menu on hover. */
  actions?: ReactNode;
  onContextMenu?: (event: MouseEvent) => void;
  dataTestClass?: string;
  children: ReactNode;
}

/** A foldable part of a NavListGroup: its title row stays in view while its rows scroll, joined to it by a line from its icon to the last of them. */
export function NavListSection({ icon, title, indent = 0, titleRef, expanded, description, onToggle, actions, onContextMenu, dataTestClass, children }: NavListSectionProps) {
  return (
    <section className={styles.section} data-expanded={expanded}>
      <Clickable
        className={dsClass(cn(rowStyles.row, rowStyles.interactive, styles.header))}
        data-size="header"
        data-indent={Math.min(indent, 3) || undefined}
        data-test-class={dataTestClass}
        aria-expanded={expanded}
        aria-description={description}
        onClick={onToggle}
        onContextMenu={onContextMenu}
      >
        <span className={styles.icon}>{icon}</span>
        <span className={styles.name} ref={titleRef}>{title}</span>
        {expanded ? <ChevronDown /> : <ChevronRight />}
        {actions ? <span className={styles.end}>{actions}</span> : null}
      </Clickable>
      <Collapsible open={expanded}>
        <div className={styles.inside} data-indent={Math.min(indent, 3) || undefined}>{children}</div>
      </Collapsible>
    </section>
  );
}
