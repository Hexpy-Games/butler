import { useRef, type HTMLAttributes, type ReactNode } from "react";
import type { DsBaseProps } from "../../lib/dsProps";
import { dsClass } from "../../lib/internal";
import { cn } from "../../lib/utils";
import { ScrollArea } from "../ScrollArea";
import type { SetupWizardIntro } from "../SetupWizardShell";
import introStyles from "../SetupWizardShell/SetupWizardIntro.module.css";
import { useSetupIntro } from "../SetupWizardShell/useSetupIntro";
import { Wallpaper, type WallpaperSource } from "../Wallpaper";
import { SetupStagePassage } from "./SetupStagePassage";
import styles from "./SetupStage.module.css";

const SETUP_WALLPAPER: WallpaperSource = { kind: "live", module: "butler.riso-print" };

interface SetupStageBaseProps extends Omit<DsBaseProps<HTMLAttributes<HTMLElement>>, "title" | "children" | "part"> {
  children: ReactNode;
  /** The current question's text: the accessible name of its region. */
  title: string;
  /** Resolved appearance theme of the wallpaper backdrop. */
  tone: "light" | "dark";
  /** How the stage first comes in (`full`: the ink intro). Decided once, when the stage first shows. */
  intro: SetupWizardIntro;
  /** Nothing but the paper shows until the host can play the intro (fonts loaded, window visible). */
  introHeld?: boolean;
  /** A new key passes to the next question. */
  stepKey: string;
  windowControls?: ReactNode;
  /** Contain the full-screen layers in the element (DS Viewer previews). */
  embedded?: boolean;
}

/** The three dots: both or neither. A flow without parts passes neither and gets no dots and no row for them. */
type SetupStageDots =
  | {
    /** 0 to 2: which of the three dots is dark. */
    part: number;
    /** Accessible name of the dots. */
    partLabel: string;
  }
  | { part?: undefined; partLabel?: undefined };

export type SetupStageProps = SetupStageBaseProps & SetupStageDots;

/**
 * Butler asks on the open backdrop, in the composition of the new-chat screen: optional dots, the mark hanging beside
 * a large title, content on the same left edge. The dots and the mark stay; only the question changes.
 */
export function SetupStage({
  children, title, tone, intro, introHeld = false, stepKey, part, partLabel, windowControls, embedded = false, className, ...props
}: SetupStageProps) {
  const { timeline, wash } = useSetupIntro(intro, introHeld);
  const scroller = useRef<HTMLDivElement>(null);
  return (
    <main {...props} className={cn(styles.screen, className)} data-embedded={embedded ? "true" : undefined} data-tone={tone}>
      {introHeld ? null : <Wallpaper intro={timeline} source={SETUP_WALLPAPER} tone={tone} />}
      {wash ? <div aria-hidden="true" className={introStyles.wash} data-test-class="setup-intro-wash" /> : null}
      <div aria-hidden="true" className={`${styles.dragLane} drag-region`} data-test-class="setup-wizard-drag-lane" />
      {windowControls ? <div className={`${styles.windowControls} no-drag`}>{windowControls}</div> : null}
      <ScrollArea className={dsClass(styles.scroll)} contentClassName={dsClass(styles.scrollContent)} dataTestClass="setup-wizard-scroll" scrollRef={scroller}>
        <section aria-label={title} className={styles.column}>
          <SetupStagePassage held={introHeld} intro={intro} part={part} partLabel={partLabel} scroller={scroller} stepKey={stepKey} timeline={timeline}>
            {children}
          </SetupStagePassage>
        </section>
      </ScrollArea>
    </main>
  );
}
