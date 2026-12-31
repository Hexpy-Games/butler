import { Children, Fragment, isValidElement, useContext, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { isDevBuild } from "../../lib/devBuild";
import { SettingsFooterSlot } from "../SettingsShell/settingsPage";
import { SettingsSection } from "./SettingsSection";
import { SettingsSectionLabelsProvider, type SettingsSectionLabels } from "./settingsPageLabels";
import styles from "./SettingsSection.module.css";

export interface SettingsPageProps {
  /** Only `SettingsSection` elements (fragments, null and false are allowed). */
  children: ReactNode;
  /** Section state copy (loading, error, retry, empty). */
  labels?: Partial<SettingsSectionLabels>;
  /** Page-wide save / reset: a bar along the bottom of the settings pane, outside the scrolling content. */
  footer?: ReactNode;
}

function assertSections(children: ReactNode) {
  Children.forEach(children, (child) => {
    if (child === null || child === undefined || typeof child === "boolean") return;
    if (isValidElement<{ children?: ReactNode }>(child) && child.type === Fragment) {
      assertSections(child.props.children);
      return;
    }
    if (!isValidElement(child) || child.type !== SettingsSection) {
      throw new Error("SettingsPage renders only SettingsSection children.");
    }
  });
}

/** A settings page: sections separated by `--settings-section-gap`, plus an optional footer bar. */
export function SettingsPage({ children, labels, footer }: SettingsPageProps) {
  if (isDevBuild()) assertSections(children);
  const slot = useContext(SettingsFooterSlot);
  return (
    <SettingsSectionLabelsProvider labels={labels}>
      <div className={styles.page} data-slot="settings-page">
        {children}
        {slot && footer ? createPortal(footer, slot) : null}
        {slot === undefined && footer ? (
          <div className={styles.footer} data-slot="settings-page-footer">{footer}</div>
        ) : null}
      </div>
    </SettingsSectionLabelsProvider>
  );
}
