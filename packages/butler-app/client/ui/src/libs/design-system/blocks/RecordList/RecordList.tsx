import type { ReactNode } from "react";
import { Card } from "../../components/Card";
import { Clickable } from "../../components/Clickable";
import { Typo } from "../../components/Typo";
import { ProgressMeter } from "../ProgressMeter";
import styles from "./RecordList.module.css";

export interface RecordListItem {
  id: string;
  mark: ReactNode;
  tone?: "neutral" | "success" | "warning" | "danger";
  title: string;
  /** The stored state in words, at the title line's end. */
  state?: string;
  text?: string;
  meta?: string;
  progress?: { value: number; max: number; label: string };
  action?: ReactNode;
  foot?: ReactNode;
  onOpen?: () => void;
}
export interface RecordListGroup {
  id: string;
  title: string;
  hideTitle?: boolean;
  hideCount?: boolean;
  items: RecordListItem[];
  omitted?: string;
}

export function RecordList({ groups }: { groups: RecordListGroup[] }) {
  return <Card padding="none" radius="lg" data-slot="record-list">
    {groups.map(group => <section key={group.id} className={styles.group} aria-label={group.title}>
      {group.hideTitle ? null : <div className={styles.heading}>
        <Typo.Label as="h3" weight="semibold">{group.title}</Typo.Label>
        {group.hideCount ? null : <Typo.Caption tone="tertiary" numeric="tabular">{group.items.length}</Typo.Caption>}
      </div>}
      {group.items.map(item => <div key={item.id} className={styles.row}>
        <span className={styles.mark} data-tone={item.tone} aria-hidden="true">{item.mark}</span>
        <div className={styles.content}>
          <div className={styles.line}>
            {item.onOpen ? <Clickable variant="text" onClick={item.onOpen}><Typo.Body as="span" weight="medium" wrap="anywhere">{item.title}</Typo.Body></Clickable>
              : <Typo.Body as="span" weight="medium" wrap="anywhere">{item.title}</Typo.Body>}
            {item.state ? <span className={styles.status}><Typo.Caption tone="secondary" numeric="tabular">{item.state}</Typo.Caption></span> : null}
          </div>
          {item.progress ? <div className={styles.meter}><ProgressMeter bare ariaLabel={item.progress.label} value={item.progress.value / item.progress.max * 100} /></div> : null}
          {item.text ? <Typo.Caption as="p" tone="secondary" wrap="anywhere">{item.text}</Typo.Caption> : null}
          {item.foot || item.meta || item.action ? <div className={styles.foot}>{item.foot ?? <><Typo.Caption tone="tertiary">{item.meta}</Typo.Caption>{item.action}</>}</div> : null}
        </div>
      </div>)}
      {group.omitted ? <Typo.Caption as="p" tone="tertiary">{group.omitted}</Typo.Caption> : null}
    </section>)}
  </Card>;
}
