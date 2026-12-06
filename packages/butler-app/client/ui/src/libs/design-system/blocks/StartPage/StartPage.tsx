import { forwardRef, useLayoutEffect, useRef, useState, type HTMLAttributes, type KeyboardEvent, type ReactNode } from "react";
import { Folder } from "../../components/Icons";
import type { DsBaseProps } from "../../lib/dsProps";
import { cn } from "../../lib/utils";
import styles from "./StartPage.module.css";

export interface StartPageProps {
  /** A page with one short section (a new user's shortcuts) sits in the upper third, with larger tiles. */
  sparse?: boolean;
  children: ReactNode;
}

/**
 * The browser's start page (a new tab): one centered column of sections on the page's paper. There is no
 * wallpaper: every tile and card casts a soft glow of its own picture onto the paper, so the page takes its
 * colour from the user's pages. All of it is static once shown (nothing animates while idle).
 * It is placed directly in its scroller (PageCard `internal`) and measures that scroller on resize only.
 */
export function StartPage({ sparse = false, children }: StartPageProps) {
  const root = useRef<HTMLDivElement | null>(null);
  const [view, setView] = useState<number | null>(null);
  useLayoutEffect(() => {
    const scroller = root.current?.parentElement;
    if (!scroller) return undefined;
    const measure = () => setView(scroller.clientHeight);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    return () => observer.disconnect();
  }, []);
  return (
    <div ref={root} className={styles.page} data-slot="start-page" data-sparse={sparse ? "true" : undefined}
      style={view === null ? undefined : { ["--start-view" as string]: `${view}px` }}>
      <div className={styles.column}>{children}</div>
    </div>
  );
}

export interface StartSectionProps {
  /** Omitted: a bare section (the shortcut tiles at the top of the page). */
  title?: string;
  /** A small mark before the title (Butler's, for what Butler found). */
  mark?: ReactNode;
  /** One quiet trailing action (a ghost xs Button). */
  action?: ReactNode;
  children: ReactNode;
}

/** A titled group of the start page. */
export function StartSection({ title, mark, action, children }: StartSectionProps) {
  return (
    <section className={styles.section} data-slot="start-section">
      {title || action ? (
        <header className={styles.sectionHead}>
          <h2 className={styles.sectionTitle}>{mark ? <span className={styles.sectionMark} aria-hidden="true">{mark}</span> : null}{title}</h2>
          {action}
        </header>
      ) : null}
      {children}
    </section>
  );
}

/**
 * `tiles`: a centered row of icon tiles. `pages`: one row of page cards (four; two in a narrow pane).
 * `finds`: three larger cards in a row (two in a narrow pane).
 */
export type StartGridKind = "tiles" | "pages" | "finds";

export function StartGrid({ kind, children }: { kind: StartGridKind; children: ReactNode }) {
  return <div className={styles.grid} data-kind={kind} data-slot="start-grid">{children}</div>;
}

/** A favicon; a missing or broken one is the name's first letter. */
export function SiteMark({ src, name, className }: { src?: string; name: string; className?: string }) {
  const [broken, setBroken] = useState<string | null>(null);
  if (src && broken !== src) return <img className={className} src={src} alt="" draggable={false} onError={() => setBroken(src)} />;
  return <span className={className} data-letter="">{name.trim().slice(0, 1).toUpperCase()}</span>;
}

export interface StartSite {
  /** Host or title, for the letter fallback. */
  name: string;
  icon?: string;
}

type TileAttributes = DsBaseProps<Omit<HTMLAttributes<HTMLDivElement>, "title" | "children">>;

export interface StartSiteTileProps extends TileAttributes {
  title: string;
  /** The site's icon; omitted or broken: the title's first letter. */
  iconSrc?: string;
  /** A folder: up to four of its sites' icons in the plate (a folder glyph when it has none). */
  folder?: readonly StartSite[];
  label?: string;
  onOpen?: () => void;
}

/**
 * A shortcut: a large icon plate, glowing in the icon's colours, and its name. A folder shows its first four
 * sites.
 */
export const StartSiteTile = forwardRef<HTMLDivElement, StartSiteTileProps>(function StartSiteTile(
  { title, iconSrc, folder, label, onOpen, onClick, onKeyDown, className, ...props }, ref,
) {
  const glow = folder ? folder.find(site => site.icon)?.icon : iconSrc;
  const open = (event: KeyboardEvent<HTMLDivElement>) => {
    onKeyDown?.(event);
    if (event.defaultPrevented || event.target !== event.currentTarget || !onOpen) return;
    if (event.key === "Enter" || event.key === " ") { event.preventDefault(); onOpen(); }
  };
  return (
    <div {...props} ref={ref} role="button" tabIndex={0} aria-label={label ?? title} onKeyDown={open}
      onClick={(event) => { onClick?.(event); if (!event.defaultPrevented) onOpen?.(); }}
      className={cn(styles.tile, className)} data-slot="start-site-tile">
      <span className={styles.tileStage}>
        {glow ? <img className={cn(styles.tileGlow, styles.glowIn)} src={glow} alt="" draggable={false} aria-hidden="true" /> : null}
        <span className={styles.tilePlate} data-folder={folder ? "true" : undefined}>
          {folder ? (folder.length ? <span className={styles.tileFolder}>{folder.slice(0, 4).map((site, index) => <SiteMark key={index} src={site.icon} name={site.name} className={styles.tileFolderIcon} />)}</span> : <Folder size="xl" />)
            : <SiteMark src={iconSrc} name={title} className={styles.tileIcon} />}
        </span>
      </span>
      <span className={styles.tileLabel}>{title}</span>
    </div>
  );
});
