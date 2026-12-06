import { useState } from "react";
import { MessageSquare, Popup } from "../../components/Icons";
import { cn } from "../../lib/utils";
import { SiteMark } from "./StartPage";
import pageStyles from "./StartPage.module.css";
import styles from "./StartPageCard.module.css";

export interface StartPageCardSource {
  /** The conversation's title. */
  label: string;
  /** Accessible name ("대화 열기: …"). */
  title?: string;
  onOpen: () => void;
}

export interface StartPageCardProps {
  /** The page's title. */
  title: string;
  /** "news.example.com". */
  host: string;
  /** "4분 전" (the `md` card). */
  age?: string;
  dateTime?: string;
  iconSrc?: string;
  /** The page's preview. Omitted or broken: art washed in the site icon's colours. */
  previewSrc?: string;
  /** `lg` only: why the page is here, in Butler's words (two lines). */
  note?: string;
  /** `lg` only: a small link back to where the page came from (the conversation). */
  source?: StartPageCardSource;
  /** `md`: a page the user was on. `lg`: a page Butler found, with its note and source. */
  size?: "md" | "lg";
  /** Accessible name; defaults to the title and host. */
  label?: string;
  onOpen: () => void;
}

/**
 * A web page as a card: its preview, title and site. The whole card opens the page; the `lg` card adds
 * Butler's note and one small link to the conversation it came from. The card glows in its preview's colours
 * (brighter on hover). The card clips its picture, so it draws the focus ring itself.
 */
export function StartPageCard({ title, host, age, dateTime, iconSrc, previewSrc, note, source, size = "md", label, onOpen }: StartPageCardProps) {
  const [loaded, setLoaded] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [brokenIcon, setBrokenIcon] = useState<string | null>(null);
  const preview = previewSrc && failed !== previewSrc ? previewSrc : undefined;
  const icon = iconSrc && brokenIcon !== iconSrc ? iconSrc : undefined;
  const glow = preview ?? icon;
  const name = title || host;
  return (
    <div className={styles.card} data-slot="start-page-card" data-size={size} data-preview={preview ? "image" : "none"}>
      {glow ? <span className={cn(styles.glow, pageStyles.glowIn)} aria-hidden="true"><img className={styles.glowImage} src={glow} alt="" draggable={false} /></span> : null}
      <div className={styles.face}>
        <button type="button" className={styles.hit} aria-label={label ?? `${name}, ${host}`} onClick={onOpen} />
        <span className={styles.media}>
          {preview ? <img className={styles.picture} src={preview} alt="" loading="lazy" draggable={false} data-loaded={loaded === preview ? "true" : undefined}
            ref={(image) => { if (image?.complete && image.naturalWidth && loaded !== preview) setLoaded(preview); }}
            onLoad={() => setLoaded(preview)} onError={() => setFailed(preview)} /> : (
            <span className={styles.art}>
              {icon ? <img className={styles.artWash} src={icon} alt="" draggable={false} aria-hidden="true" /> : null}
              <span className={styles.artPlate}>
                {icon ? <img className={styles.artIcon} src={icon} alt="" draggable={false} onError={() => setBrokenIcon(icon)} />
                  : <span className={styles.artIcon} data-letter="">{name.trim().slice(0, 1).toUpperCase()}</span>}
              </span>
            </span>
          )}
          <span className={styles.cue} aria-hidden="true"><Popup size="sm" /></span>
        </span>
        <span className={styles.body}>
          <span className={styles.title}>{name}</span>
          {size === "lg" && note ? <span className={styles.note}>{note}</span> : null}
          <span className={styles.foot}>
            <span className={styles.site}>
              {preview ? <span className={styles.sitePlate}><SiteMark src={icon} name={host} className={styles.siteIcon} /></span> : null}
              <span className={styles.siteHost}>{host}</span>
              {size === "md" && age ? <time className={styles.siteAge} dateTime={dateTime}>{age}</time> : null}
            </span>
            {size === "lg" && source ? (
              <button type="button" className={styles.source} aria-label={source.title ?? source.label} onClick={source.onOpen}>
                <MessageSquare size="xs" /><span className={styles.sourceLabel}>{source.label}</span>
              </button>
            ) : null}
          </span>
        </span>
      </div>
    </div>
  );
}
