import type { DsPrivateStyleProps } from "../../lib/dsProps";
import type { CSSProperties, ReactNode } from "react";
import { Collapsible } from "../../components/Collapsible";
import { ChevronDown, ChevronRight } from "../../components/Icons";
import { NavRow } from "../NavRow";
import rowStyles from "../NavRow/NavRow.module.css";
import { cn } from "../../lib/utils";
import styles from "./CollapsibleNavGroup.module.css";
import { dsClass } from "../../lib/internal";

export interface CollapsibleNavGroupProps extends DsPrivateStyleProps {
  /** Icon element to display */
  icon?: ReactNode;
  /** Group label */
  label: ReactNode;
  /** Whether the group is expanded */
  expanded: boolean;
  /** Toggle handler */
  onToggle: () => void;
  /** Child navigation items */
  children: ReactNode;
  /** Actions to display on the group header */
  actions?: ReactNode;
  /** Header state for assistive technology (such as Unread inside a folded group). */
  ariaDescription?: string;
  /** Opt-in tree hierarchy; flat remains the default for existing navigation. */
  indented?: boolean;
  /** Opt-in stacked sticky header, relative to the outer list scroll container. */
  stickyDepth?: number;
  /** Show the chevron right after the title. Pass it only when the group has rows to hide. */
  disclosure?: boolean;
  /** Test identifier for the group header row */
  dataTestClass?: string;
  /** Test identifier for the collapsible content region */
  contentDataTestClass?: string;
}

export function CollapsibleNavGroup({
  icon,
  label,
  expanded,
  onToggle,
  children,
  actions,
  ariaDescription,
  className,
  indented = false,
  stickyDepth,
  disclosure = false,
  dataTestClass,
  contentDataTestClass,
}: CollapsibleNavGroupProps) {
  return (
    <div
      className={cn(
        styles.group,
        stickyDepth !== undefined && styles.stickyGroup,
        className,
      )}
      style={
        stickyDepth === undefined
          ? undefined
          : ({ "--nav-sticky-depth": stickyDepth } as CSSProperties)
      }
    >
      <NavRow
        icon={icon}
        label={disclosure ? <span className={rowStyles.titled}><span>{label}</span>{expanded
          ? <ChevronDown className={dsClass(rowStyles.disclosure)} /> : <ChevronRight className={dsClass(rowStyles.disclosure)} />}</span> : label}
        actions={actions}
        actionsVisibility={indented ? "visible" : "hover"}
        onClick={onToggle}
        className={dsClass(styles.header)}
        dataTestClass={dataTestClass}
        ariaExpanded={expanded}
        ariaDescription={ariaDescription}
      />
      <Collapsible
        open={expanded}
        className={dsClass(styles.content)}
        data-test-class={contentDataTestClass}
        data-sticky-clip={stickyDepth !== undefined ? "branch" : undefined}
      >
        <div className={cn(styles.items, indented && styles.indented)}>
          {children}
        </div>
      </Collapsible>
    </div>
  );
}
