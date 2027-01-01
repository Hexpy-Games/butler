import { useId, type HTMLAttributes, type ReactNode, type Ref } from "react";
import { Card } from "../../components/Card";
import { Clickable } from "../../components/Clickable";
import { Collapsible } from "../../components/Collapsible";
import { ChevronRight } from "../../components/Icons";
import { Typo } from "../../components/Typo";
import type { DsBaseProps } from "../../lib/dsProps";
import { dsClass } from "../../lib/internal";
import styles from "./MessageCard.module.css";

export interface MessageCardProps extends Omit<DsBaseProps<HTMLAttributes<HTMLDivElement>>, "title" | "children"> {
  cardRef?: Ref<HTMLDivElement>;
  /** What the card is, or how it stands; without one the title takes the icon's place. */
  icon?: ReactNode;
  tone?: "neutral" | "accent" | "success" | "danger";
  title: ReactNode;
  /** The quiet line under the title. */
  detail?: ReactNode;
  /** Controls at the end of the title line. */
  actions?: ReactNode;
  /** Decision buttons under the content, at the card's end. */
  footer?: ReactNode;
  /** The title line opens something. */
  onOpen?: () => void;
  /** The title line shows and hides the content: a chevron follows the title. */
  expanded?: boolean;
  onToggle?: () => void;
  /** Accessible name of the title line when it opens or toggles. */
  headerLabel?: string;
  /** `text`: under the title. `rows`: under the title too, for rows that bring their own inline padding. */
  content?: "text" | "rows";
  children?: ReactNode;
}

/** Everything Butler puts in the conversation as a card: icon, title, one quiet line, then its content. */
export function MessageCard({ cardRef, icon, tone = "neutral", title, detail, actions, footer, onOpen, expanded, onToggle, headerLabel, content = "text", children, className, ...props }: MessageCardProps) {
  const contentId = useId();
  const header = <>
    {icon ? <span className={styles.icon} data-tone={tone} aria-hidden="true">{icon}</span> : null}
    <span className={styles.heading}>
      <span className={styles.titleLine}>
        <Typo.Body as="span" weight="medium" truncate title={typeof title === "string" ? title : undefined}>{title}</Typo.Body>
        {onToggle ? <span className={styles.turn} data-open={expanded || undefined} aria-hidden="true"><ChevronRight size="sm" /></span> : null}
      </span>
      {detail ? <span className={styles.detail}>{detail}</span> : null}
    </span>
  </>;
  const press = onToggle ?? onOpen;
  const body = children ? <div className={styles.content} data-content={content}>{children}</div> : null;
  return (
    <Card ref={cardRef} surface="message" radius="lg" padding="none" className={dsClass(styles.card, className)} data-icon={icon ? "true" : undefined} {...props}>
      <div className={styles.top}>
        {press ? <Clickable className={dsClass(styles.header)} data-test-class="message-card-header" stretch aria-label={headerLabel} aria-expanded={onToggle ? Boolean(expanded) : undefined}
          aria-controls={onToggle && expanded ? contentId : undefined} onClick={press}>{header}</Clickable>
          : <div className={styles.header}>{header}</div>}
        {actions ? <div className={styles.actions}>{actions}</div> : null}
      </div>
      {onToggle ? <Collapsible id={contentId} role="region" aria-label={typeof title === "string" ? title : headerLabel} open={Boolean(expanded)}>{body}</Collapsible> : body}
      {footer ? <div className={styles.footer}>{footer}</div> : null}
    </Card>
  );
}
