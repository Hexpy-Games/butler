import type { DsPrivateStyleProps } from "../../lib/dsProps";
import type { HTMLAttributes, ReactNode } from "react";
import { Clickable } from "../../components/Clickable";
import { cn } from "../../lib/utils";
import { windowDragClassName, type WindowDragProps } from "../../lib/windowDrag";
import styles from "./NavRow.module.css";
import { NavRowContent } from "./NavRowContent";
import type { SidebarDensity } from "../SidebarShell/SidebarShell";
import { dsClass } from "../../lib/internal";

/** A hue for a primary menu entry's icon; the label keeps the row color. */
export type NavRowIconTone = "indigo" | "lavender" | "green" | "sky" | "violet";

export interface NavRowProps extends DsPrivateStyleProps, WindowDragProps {
  /** Icon element to display at the start */
  icon?: ReactNode;
  /** Color the icon alone; omit for the quiet row color. */
  iconTone?: NavRowIconTone;
  /** Expose a supplied icon action to keyboard and assistive technology. */
  iconInteractive?: boolean;
  /** Multi-line label with vertical breathing room and first-line icon alignment. */
  multiline?: boolean;
  /** Label text or element */
  label: ReactNode;
  /** Full-width second line, independent of the first-line action track. */
  meta?: ReactNode;
  /** Optional badge text or number */
  badge?: ReactNode;
  /** Whether this row is currently active/selected */
  active?: boolean;
  /** Whether this row is disabled */
  disabled?: boolean;
  /** Action buttons or elements to display on the right */
  actions?: ReactNode;
  /** Visibility mode for actions: always visible or only on hover */
  actionsVisibility?: "visible" | "hover" | "hover-compact-hidden";
  /** Test identifier */
  dataTestClass?: string;
  /** Click handler */
  onClick?: HTMLAttributes<HTMLDivElement>["onClick"];
  /** Context menu handler */
  onContextMenu?: HTMLAttributes<HTMLDivElement>["onContextMenu"];
  /** Accessible label (falls back to label if string) */
  ariaLabel?: string;
  /** Row state for assistive technology (such as Unread); the row's name hides the marks inside it. */
  ariaDescription?: string;
  /** Expanded state for tree-like navigation rows */
  ariaExpanded?: boolean;
  /** Row density; omit inside a SidebarShell to follow the shell's density. */
  density?: SidebarDensity;
  /** Keep an empty icon column so the label aligns with iconned rows. */
  reserveIcon?: boolean;
}

export function NavRow({
  icon,
  iconTone,
  iconInteractive = false,
  multiline = false,
  label,
  meta,
  badge,
  active = false,
  disabled = false,
  actions,
  actionsVisibility = "visible",
  className,
  dataTestClass,
  onClick,
  onContextMenu,
  ariaLabel,
  ariaDescription,
  ariaExpanded,
  density,
  reserveIcon = false,
  windowDrag,
}: NavRowProps) {
  const hasHoverActions = Boolean(actions && actionsVisibility !== "visible");
  const content = (
    <NavRowContent icon={icon} iconTone={disabled ? undefined : iconTone} reserveIcon={reserveIcon} iconInteractive={iconInteractive} label={label}
      badge={badge} actions={actions} actionsVisibility={actionsVisibility} meta={meta} />
  );

  const rowClassName = cn(
    styles.row,
    multiline && styles.multiline,
    active && styles.active,
    disabled && styles.disabled,
    onClick && styles.interactive,
    windowDragClassName(windowDrag),
    className,
  );

  const accessibleLabel =
    ariaLabel ?? (typeof label === "string" ? label : undefined);

  if (onClick && !disabled) {
    return (
      <Clickable
        aria-current={active ? "page" : undefined}
        aria-label={accessibleLabel}
        aria-description={ariaDescription}
        aria-disabled={disabled}
        className={dsClass(rowClassName)}
        data-has-hover-actions={hasHoverActions ? "true" : undefined}
        data-test-class={dataTestClass}
        data-sidebar-density={density}
        title={accessibleLabel}
        aria-expanded={ariaExpanded}
        stretch
        onClick={onClick}
        onContextMenu={onContextMenu}
      >
        {content}
      </Clickable>
    );
  }

  return (
    <div
      className={rowClassName}
      data-test-class={dataTestClass}
      data-sidebar-density={density}
      title={accessibleLabel}
      aria-description={ariaDescription}
      aria-disabled={disabled}
      aria-expanded={ariaExpanded}
      data-has-hover-actions={hasHoverActions ? "true" : undefined}
    >
      {content}
    </div>
  );
}
