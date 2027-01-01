import type { ReactNode } from "react";
import styles from "./NavListBar.module.css";

/** Over a list's rows: the buttons that leave it (the list above, the page of the whole). SidebarShell `header` with `surface="list"`. */
export function NavListBar({ children }: { children: ReactNode }) {
  return <div className={styles.bar}>{children}</div>;
}

export function NavListBarButton({ icon, label, active = false, onClick, dataTestClass }: { icon: ReactNode; label: string; active?: boolean; onClick: () => void; dataTestClass?: string }) {
  return (
    <button type="button" className={styles.button} data-active={active || undefined} data-test-class={dataTestClass} aria-current={active ? "page" : undefined} onClick={onClick}>
      {icon}
      {label}
    </button>
  );
}
