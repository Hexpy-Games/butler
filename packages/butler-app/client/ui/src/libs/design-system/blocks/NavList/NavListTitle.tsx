import type { ReactNode } from "react";
import { ChevronDown } from "../../components/Icons";
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from "../../components/DropdownMenu";
import styles from "./NavListTitle.module.css";

export interface NavListTitleProps {
  children: string;
  /** DropdownMenuItems; the title then opens them (switch to a sibling). */
  menu?: ReactNode;
  menuLabel?: string;
  /** Trailing IconButtons. */
  tools?: ReactNode;
}

/** The title row of a list column: SidebarShell `titlebar` with `surface="list"`. */
export function NavListTitle({ children, menu, menuLabel, tools }: NavListTitleProps) {
  return (
    <div className={styles.bar}>
      <h2 className={styles.title}>
        {menu ? (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <button type="button" className={styles.switcher} aria-label={menuLabel}>
                <span className={styles.name}>{children}</span>
                <ChevronDown />
              </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" sideOffset={6}>{menu}</DropdownMenuContent>
          </DropdownMenu>
        ) : <span className={styles.name}>{children}</span>}
      </h2>
      {tools ? <div className={styles.tools}>{tools}</div> : null}
    </div>
  );
}
