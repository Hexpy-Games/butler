import type { ReactNode } from "react";
import { IconButton } from "../../components/IconButton";
import { X } from "../../components/Icons";
import { Typo } from "../../components/Typo";
import styles from "./QuotedPassage.module.css";

export interface QuotedPassageProps {
  text: string;
  code?: boolean;
  lines?: 1 | 2 | 3 | 5;
  onOpen?: () => void;
  openLabel?: string;
  onRemove?: () => void;
  removeLabel?: string;
}

export function QuotedPassageList({ children }: { children: ReactNode }) {
  return <div className={styles.list} data-slot="quoted-passages">{children}</div>;
}

export function QuotedPassage({ text, code, lines = 2, onOpen, openLabel, onRemove, removeLabel }: QuotedPassageProps) {
  const Text = code ? Typo.Code : Typo.Text;
  const body = <Text as="span" wrap="pre" lineClamp={lines === 1 ? undefined : lines} tone="secondary">{text}</Text>;
  return <div className={styles.quote} data-slot="quoted-passage">
    <div className={styles.body} data-single-line={lines === 1 ? "" : undefined}>
      {onOpen ? <button type="button" className={styles.source} aria-label={openLabel} onClick={onOpen}>{body}</button> : body}
    </div>
    {onRemove && <span className={styles.remove}>
      <IconButton label={removeLabel ?? ""} onClick={onRemove}><X size="sm" /></IconButton>
    </span>}
  </div>;
}
