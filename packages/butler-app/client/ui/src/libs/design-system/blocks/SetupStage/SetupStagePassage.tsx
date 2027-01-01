import { Component, createRef, type ReactNode, type RefObject } from "react";
import { motionDuration, prefersReducedMotion } from "../../lib/motion";
import type { WallpaperIntroTimeline } from "../Wallpaper/intro/introTimeline";
import { SetupWizardMark, type SetupWizardIntro } from "../SetupWizardShell";
import { runSetupIntro, type SetupIntroPhase, type SetupIntroRun } from "../SetupWizardShell/setupIntro";
import introStyles from "../SetupWizardShell/SetupWizardIntro.module.css";
import { copyFrame, type SetupMorphBox } from "../SetupWizardShell/setupMorphLayers";
import { scheduleArrival, textGoneMs } from "./passageTiming";
import styles from "./SetupStage.module.css";

interface PassageProps {
  children: ReactNode;
  stepKey: string;
  intro: SetupWizardIntro;
  timeline: WallpaperIntroTimeline | null;
  held: boolean;
  part?: number;
  partLabel?: string;
  /** The stage's scrolling viewport. */
  scroller: RefObject<HTMLDivElement | null>;
}

interface PassageState {
  /** The step whose question is arriving. */
  moving: string | null;
  /** The arriving question can't be seen yet, so it takes no pointer. */
  unseen: boolean;
  introPhase: SetupIntroPhase;
}

interface Leaving {
  copy: HTMLElement;
  box: SetupMorphBox;
  /** How far the stage was scrolled. */
  scrolled: number;
}

/** One question leaves completely before the next one arrives, so two texts never share a place. */
export class SetupStagePassage extends Component<PassageProps, PassageState> {
  /** Until the reveal starts nothing but the paper shows; while it runs a click or a key skips it. */
  state: PassageState = { moving: null, unseen: false, introPhase: this.props.held || (this.props.intro === "full" && this.props.timeline) ? "pending" : null };
  private readonly root = createRef<HTMLDivElement>();
  private readonly frame = createRef<HTMLDivElement>();
  private readonly ghosts = createRef<HTMLDivElement>();
  private readonly surface = createRef<HTMLDivElement>();
  private readonly clear = createRef<HTMLDivElement>();
  private run: SetupIntroRun | null = null;
  /** How the stage first came in, fixed once it shows: a later `intro` must not start a second entrance. */
  private entrance: "drawn" | "plain" | null = null;
  private settle: ReturnType<typeof setTimeout> | undefined;
  private drop: ReturnType<typeof setTimeout> | undefined;
  /** Cancels the pending end of the arriving state. */
  private stopArrival: (() => void) | undefined;

  getSnapshotBeforeUpdate(previous: PassageProps): Leaving | null {
    if (previous.stepKey === this.props.stepKey || prefersReducedMotion() || !this.frame.current) return null;
    return { copy: copyFrame(this.frame.current), box: this.box(), scrolled: this.props.scroller.current?.scrollTop ?? 0 };
  }

  componentDidMount() {
    if (!this.props.held) this.begin();
  }

  componentDidUpdate(previous: PassageProps, _state: PassageState, leaving: Leaving | null) {
    if (previous.held && !this.props.held) this.release();
    if (previous.stepKey === this.props.stepKey) return;
    // A new question starts at its top.
    if (this.props.scroller.current) this.props.scroller.current.scrollTop = 0;
    if (leaving) this.pass(leaving);
    else this.cut();
  }

  componentWillUnmount() {
    clearTimeout(this.settle);
    clearTimeout(this.drop);
    this.stopArrival?.();
    this.run?.dispose();
  }

  private pass({ copy, box, scrolled }: Leaving) {
    for (const node of [copy, ...copy.querySelectorAll("[id]")]) node.removeAttribute("id");
    copy.className = styles.ghost ?? "";
    // Where it was on screen, now that the stage is back at its top.
    copy.style.top = `${-scrolled}px`;
    this.ghosts.current?.replaceChildren(copy);
    clearTimeout(this.drop);
    this.drop = setTimeout(() => copy.remove(), textGoneMs() + motionDuration("fast"));
    this.keepOut(box);
    this.setState({ moving: this.props.stepKey, unseen: true });
    this.stopArrival?.();
    // Once arrived, nothing may replay the animations.
    this.stopArrival = scheduleArrival(() => this.setState({ unseen: false }), () => this.setState({ moving: null, unseen: false }));
  }

  /** The next question is just there, and an arrival still under way ends. */
  private cut() {
    this.run?.stepChanged(null, null);
    this.stopArrival?.();
    if (this.state.moving !== null) this.setState({ moving: null, unseen: false });
  }

  /** The print may leave the new question's place at once, but closes in on the old one only after it has gone. */
  private keepOut(before: SetupMorphBox) {
    const clear = this.clear.current!;
    clear.style.minHeight = "";
    const next = this.box();
    clearTimeout(this.settle);
    if (next.height >= before.height) return this.run?.stepChanged(before, next);
    clear.style.minHeight = `${before.height}px`;
    this.settle = setTimeout(() => {
      clear.style.minHeight = "";
      this.run?.stepChanged(before, this.box());
    }, textGoneMs());
  }

  private box(): SetupMorphBox {
    const root = this.root.current!.getBoundingClientRect();
    const card = this.clear.current!.getBoundingClientRect();
    return { left: card.left - root.left, top: card.top - root.top, width: card.width, height: card.height };
  }

  private begin() {
    const { timeline, intro } = this.props, stage = this.root.current, surface = this.surface.current;
    if (!timeline || !stage || !surface) return;
    this.run = runSetupIntro({ stage, surface, timeline, frame: () => stage, rerun: intro !== "full", onPhase: (introPhase) => this.setState({ introPhase }) });
  }

  private release() {
    this.begin();
    if (this.props.intro !== "full" || !this.props.timeline) this.setState({ introPhase: null });
  }

  render() {
    const { children, held, intro, part, partLabel, stepKey } = this.props;
    if (!held) this.entrance ??= intro === "full" ? "drawn" : "plain";
    return (
      <div className={`${styles.stage} ${introStyles.stage}`} data-entrance={this.entrance ?? undefined} data-intro={this.state.introPhase ?? undefined} ref={this.root}>
        <div aria-hidden="true" className={styles.surface} hidden ref={this.surface} />
        <div className={styles.clear} data-setup-card="" ref={this.clear}>
          <div className={styles.rows}>
            <div className={styles.persistent} data-dots={part === undefined ? undefined : ""}>
              <div className={styles.mark} data-slot="setup-stage-mark"><SetupWizardMark /></div>
              {part === undefined ? null : <div aria-label={partLabel} className={styles.dots} role="img">
                {[0, 1, 2].map((dot) => <span data-at={dot < part ? "done" : dot === part ? "now" : undefined} key={dot} />)}
              </div>}
            </div>
            <div className={styles.swap} data-setup-rows="">
              <div aria-hidden="true" inert ref={this.ghosts} />
              <div className={styles.frame} data-moving={this.state.moving === stepKey ? "true" : undefined} data-setup-rows=""
                data-unseen={this.state.moving === stepKey && this.state.unseen ? "true" : undefined} key={stepKey} ref={this.frame}>
                {children}
              </div>
            </div>
          </div>
        </div>
      </div>
    );
  }
}
