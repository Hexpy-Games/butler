import { useEffect, useRef, type ReactNode } from "react";
import { Tooltip } from "../../components/Tooltip";
import { cn } from "../../lib/utils";
import styles from "./NavRail.module.css";

export interface NavRailProps {
  children: ReactNode;
  /** Items held at the bottom edge (updates, settings). */
  footer?: ReactNode;
  ariaLabel?: string;
}

/** The app's places as one column of icons (AdaptiveShellRail holds it). */
export function NavRail({ children, footer, ariaLabel }: NavRailProps) {
  return (
    <nav className={styles.rail} aria-label={ariaLabel}>
      {children}
      {footer ? <div className={styles.footer}>{footer}</div> : null}
    </nav>
  );
}

export interface NavRailItemProps {
  /** Accessible name and tooltip. */
  label: string;
  icon: ReactNode;
  tone?: "sky" | "lavender" | "green" | "indigo" | "violet";
  active?: boolean;
  /** Something new inside; the text names it for assistive technology. */
  notice?: string;
  disabled?: boolean;
  onClick?: () => void;
  /** The pointer rests on the item: show what it holds, in place of its tooltip. */
  onRest?: () => void;
  dataTestClass?: string;
}

/** Long enough that a pointer passing by opens nothing. */
const REST_MS = 120;

export function NavRailItem({ label, icon, tone, active = false, notice, disabled, onClick, onRest, dataTestClass }: NavRailItemProps) {
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const leave = () => clearTimeout(timer.current);
  useEffect(() => leave, []);
  return (
    <Tooltip label={label} side="right" open={onRest ? false : undefined}>
      <button
        type="button"
        className={cn(styles.item, active && styles.active)}
        data-tone={tone}
        data-test-class={dataTestClass}
        aria-label={label}
        aria-description={notice}
        aria-current={active ? "page" : undefined}
        aria-disabled={disabled || undefined}
        onClick={disabled ? undefined : () => { leave(); onClick?.(); }}
        onPointerEnter={onRest && (event => { if (event.pointerType === "mouse") timer.current = setTimeout(onRest, REST_MS); })}
        onPointerLeave={leave}
      >
        {icon}
        {notice ? <span className={styles.notice} aria-hidden="true" /> : null}
      </button>
    </Tooltip>
  );
}

/** Butler's mark, drawn solid so it holds its shape at the rail's icon size. */
export function NavRailMark() {
  return (
    <svg className={styles.mark} viewBox="128 128 944 944" fill="currentColor" stroke="currentColor" strokeWidth="68" strokeLinejoin="round" aria-hidden="true">
      <path d="M600 600L300 464A329.43 329.43 0 0 0 300 736ZM600 600L900 464A329.43 329.43 0 0 1 900 736Z" />
      <circle cx="600" cy="600" r="435" strokeWidth="74" fill="none" />
    </svg>
  );
}
