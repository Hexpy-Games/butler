// Round 17: what the three simulations share. The window is laid out once at a fixed
// size and scaled as one piece; the conversation, messages and composer are the app's own components. Every moving
// piece is marked with `data-k` and moved by the engine (transform and opacity only).
import markdown from "@/butler-ds/blocks/MarkdownContent/MarkdownContent.module.css";
import {
  Button, ChevronRight, CopyButton, MessageFooter, MessageStatusLabel, MessageStatusRow, Stack, WorkActivityBlock, type WorkActivityToolItem,
  ButlerThinkingMark, ComposerCard, ComposerCardTextarea, ComposerCardToolbar, ComposerCardToolbarSpacer, ComposerControl, ComposerSendButton,
  ContextDonutButton, IconButton, Plus, AppleReminder, ButtonContainer, FileText, Globe2, MoreHorizontal, PanelLeft, ShieldEnergy, ShieldQuestion, Typo,
} from "@/butler-ds";
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { APP } from "./copy";
import { createPlayer, point, type Player, type Scenario, bursts } from "./engine";
import { L } from "../lang";

/** `wide` (round 35): the project dashboard's window, wide enough for the board's five lanes as the app lays them out. */
/** `tall` (round 44): the window the camera scenes play in, tall enough for a conversation and a document. */
export type SimSize = "desktop" | "phone" | "wide" | "note" | "tall" | "duo" | "long";
export interface SimProps { size: SimSize; playing: boolean; still: boolean; bar: HTMLElement | null; onEnded: () => void; /** Round 44: the window sits on a stage and the scene's camera frames it (engine.ts `cam`). */ camera?: boolean; /** Hold the scenario at this moment (ms): a still for the page below the hero. */ at?: number; /** Round 35: hands the player to a pinned scene, which seeks and plays it by the line on screen. */ control?: (player: Player | null) => void; /** End the scenario here (ms): a short clip of its opening. */ loop?: number }
/** The window's own pixels. Smaller than it is shown on a desktop, so the product reads large in the hero. */
export const WINDOW = { desktop: { width: 875, height: 500 }, phone: { width: 340, height: 520 }, wide: { width: 1360, height: 820 }, note: { width: 540, height: 300 }, tall: { width: 980, height: 800 }, duo: { width: 1280, height: 800 }, long: { width: 980, height: 1150 } } as const;

/** Runs a scenario on the simulation root: from the top when playing, its still under reduced motion. */
export function useSim(root: RefObject<HTMLDivElement | null>, build: () => Scenario, { playing, still, bar, onEnded, at, loop, control }: SimProps) {
  const player = useRef<Player | null>(null);
  const latest = useRef({ playing, onEnded, build });
  latest.current = { playing, onEnded, build };
  useEffect(() => {
    let cancelled = false;
    const start = () => {
      if (cancelled || !root.current) return;
      const scenario = latest.current.build();
      // ?hold=<ms> shows the scenario held at that moment (for captures and side-by-side checks).
      if (loop) scenario.total = Math.min(loop, scenario.total);
      const hold = at ?? Number(new URLSearchParams(window.location.search).get("hold"));
      if (hold > 0) scenario.still = Math.min(hold, scenario.total);
      root.current.dataset.total = String(scenario.total);
      const made = createPlayer(root.current, scenario, bar, () => latest.current.onEnded());
      player.current = made;
      if (control) { made.restart(); control(made); return; }
      if (still || hold > 0) made.still(); else { made.restart(); if (latest.current.playing) made.play(); }
    };
    // Measured once, after the faces are in: nothing is measured again while it plays.
    void document.fonts.ready.then(() => requestAnimationFrame(start));
    return () => { cancelled = true; control?.(null); player.current?.dispose(); player.current = null; };
  }, [root, still, bar]);
  useEffect(() => { if (still || at || new URLSearchParams(window.location.search).has("hold")) return; if (playing) player.current?.play(); else player.current?.pause(); }, [playing, still]);
}

export function SimFrame({ size, simRef, children, camera = false }: { size: SimSize; simRef: RefObject<HTMLDivElement | null>; children: ReactNode; camera?: boolean }) {
  const { width, height } = WINDOW[size];
  const frame = useRef<HTMLDivElement | null>(null);
  const holder = useRef<HTMLDivElement | null>(null);
  const [scale, setScale] = useState(0);
  useLayoutEffect(() => {
    const element = frame.current;
    if (!element) return undefined;
    // On a stage the camera places the window (its last shot again when the stage changes size).
    const measure = () => { if (camera) { if (holder.current) point(holder.current); } else setScale(element.clientWidth / width); };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [width, camera]);
  if (camera) {
    return (
      <div className="n-sim-frame" data-stage="" ref={frame}>
        <div className="n-cam" data-cam="" ref={holder} style={{ width, height }}>
          <div className="n-sim" data-size={size} ref={simRef} style={{ width, height }}>{children}</div>
        </div>
      </div>
    );
  }
  return (
    <div className="n-sim-frame" ref={frame}>
      <div className="n-sim" data-size={size} ref={simRef} style={{ width, height, transform: `scale(${scale})`, opacity: scale ? 1 : 0 }}>{children}</div>
    </div>
  );
}

/**
 * The window's title row, as the app draws it with the sidebar closed (components/layout/Titlebar.tsx): the sidebar
 * toggle, the title and its menu, then 세션 정보 and the pane toggles (파일 보기, 브라우저) in the app's order, each the
 * app's own icon button. `trailing` replaces the browser toggle when a scene shows it pressed.
 */
export function Titlebar({ titles, trailing }: { titles: readonly { k?: string; text: string }[]; trailing?: ReactNode }) {
  return (
    <div className="n-titlebar">
      <span className="n-toggle"><IconButton label={APP.chrome.showSidebar} tabIndex={-1}><PanelLeft size="md" /></IconButton></span>
      <span className="n-titles">
        {titles.map((title, index) => <strong className={index === 0 ? (titles.length > 1 ? "n-out" : undefined) : "n-fade"} data-k={title.k} key={title.text}>{title.text}</strong>)}
      </span>
      <span className="n-dots"><IconButton label={APP.chrome.more} tabIndex={-1}><MoreHorizontal size="md" /></IconButton></span>
      <span className="n-titlebar-end">
        <ButtonContainer size="icon-sm"><IconButton label={APP.chrome.sessionInfo} pane="aside" tabIndex={-1}><AppleReminder size="md" /></IconButton></ButtonContainer>
        <ButtonContainer size="icon-sm" wrap={false}>
          <IconButton label={APP.chrome.fileViewer} pane="viewer" tabIndex={-1}><FileText size="md" /></IconButton>
          {trailing ?? <IconButton label={APP.chrome.browser} pane="browser" tabIndex={-1}><Globe2 size="md" /></IconButton>}
        </ButtonContainer>
      </span>
    </div>
  );
}

/**
 * Text that streams in: one span per burst, hidden until its cue. Each carries the app's own class for a freshly
 * appended chunk (MarkdownContent's stream reveal: opacity only, 160 ms), so the fade is the product's.
 */
export function Flow({ k, text }: { k: string; text: string }) {
  return <>{bursts(text).map((part, index) => <span className={`n-chunk ${markdown.streamChunk ?? ""}`} data-k={`${k}.${index}`} key={index}>{part}</span>)}</>;
}

/** One message in the column. It holds its final place from the start and only fades and rises in. */
export function Msg({ k, children, side }: { k: string; children: ReactNode; side?: "user" }) {
  return <div className="n-msg n-rise" data-k={k} data-side={side}>{children}</div>;
}

/** The conversation: every message is laid out once; the column is moved as a whole so the newest rests at the bottom. */
export function Chat({ children, composer, over }: { children: ReactNode; composer: ReactNode; over?: ReactNode }) {
  return (
    <div className="n-chat">
      <div className="n-view" data-k="view">
        <div className="n-col" data-k="col" data-mv="">{children}</div>
        <div className="n-think n-fade" data-k="think"><StatusLine label={APP.thinking} /></div>
      </div>
      {over}
      <div className="n-composer" data-k="composer">{composer}</div>
    </div>
  );
}

/** The app's status line: 버틀러's mark and a label. Running (the mark works, the label shimmers) or settled. */
export function StatusLine({ label, done = false }: { label: string; done?: boolean }) {
  return (
    <MessageStatusLabel mark={<ButlerThinkingMark state={done ? "idle" : "working"} />} shimmer={!done} title={label}>
      {done ? <Typo.Caption as="span">{label}</Typo.Caption> : <Typo.Body as="p" minWidth="0" tone="secondary">{label}</Typo.Body>}
    </MessageStatusLabel>
  );
}

/** The activity record's header, as the app's timeline draws it: collapsed, one inline button. Live and done are stacked and cross-faded. */
export function ActivityHeader() {
  const header = (text: string) => <Button iconEnd={<ChevronRight size="sm" />} tabIndex={-1} text={text} type="button" variant="inline" />;
  return <span className="n-stack n-activity"><span className="n-out" data-k="hl">{header(APP.activityLive)}</span><span className="n-fade" data-k="hd">{header(APP.activityDone)}</span></span>;
}

/** The current step under a live header: the app's compact activity block (title, phase and time, the tools so far). */
export function ActivityStep({ title, meta, tools }: { title: string; meta: string; tools: WorkActivityToolItem[] }) {
  return <WorkActivityBlock density="compact" description={<Stack as="span" gap="xs"><Typo.Caption as="span">{meta}</Typo.Caption></Stack>} title={title} tools={tools} />;
}

/** Under a settled answer in a topic conversation: copy, how long it worked, when; then the "answer done" line. */
export function AnswerFoot({ text, worked, time }: { text: string; worked: string; time: string }) {
  return (
    <>
      <MessageFooter><CopyButton copiedLabel={APP.copied} label={APP.copy} text={text} /><span>{APP.workedFor(worked)}</span><Typo.Text as="time" numeric="tabular">{time}</Typo.Text></MessageFooter>
      <MessageStatusRow><StatusLine done label={APP.answerDone} /></MessageStatusRow>
    </>
  );
}

/** Text that will be typed: one span per character (revealed with opacity, so nothing reflows) and a caret. */
function Typed({ k, text }: { k: string; text: string }) {
  return (
    <span className="n-type" data-k={k}>
      <span className="n-caret" data-caret="" />
      {[...text].map((char, index) => <span data-ch="" key={index} style={{ "--i": index } as CSSProperties}>{char}</span>)}
    </span>
  );
}

/** The app's composer. The text field is the real one; typed text is drawn over it so that it can appear key by key. */
/** `bare`: the composer as the newer app draws it in a recording (the + and the send button only). */
export function Composer({ size, lines, above, below, access = "ask", bare = false, later }: { size: SimSize; lines: readonly { k: string; text: string }[]; above?: ReactNode; /** Under the text, where the app lists what is attached (ComposerAttachments). */ below?: ReactNode; access?: "ask" | "auto"; bare?: boolean; /** A second placeholder the script swaps in (the project dashboard's own). */ later?: { k: string; text: string } }) {
  const over = useRef<HTMLDivElement | null>(null);
  // The overlay takes the field's own type and padding, so typed text sits exactly where the app would put it.
  useLayoutEffect(() => {
    const layer = over.current;
    const field = layer?.parentElement?.querySelector("textarea");
    if (!layer || !field) return;
    const style = getComputedStyle(field);
    layer.style.font = style.font; layer.style.letterSpacing = style.letterSpacing; layer.style.padding = style.padding; layer.style.color = style.color;
  }, [size]);
  return (
    <ComposerCard onSubmit={(submit) => submit.preventDefault()}>
      {above}
      <div className="n-input">
        <ComposerCardTextarea aria-label={APP.placeholder} readOnly rows={1} tabIndex={-1} value="" />
        <div aria-hidden="true" className="n-input-over" ref={over}>
          <span className="n-placeholder n-out" data-k="ph">{APP.placeholder}</span>
          {later ? <span className="n-placeholder n-fade" data-k={later.k} style={{ position: "absolute", inset: 0, padding: "inherit" }}>{later.text}</span> : null}
          {lines.map((line) => <Typed k={line.k} key={line.k} text={line.text} />)}
        </div>
      </div>
      {below}
      <ComposerCardToolbar>
        <IconButton label={L("추가 기능", "More options")} tabIndex={-1}><Plus size="md" /></IconButton>
        {bare ? null : <ComposerControl compact={size === "phone" || size === "duo" ? "icon" : "label"} icon={access === "auto" ? <ShieldEnergy size="md" /> : <ShieldQuestion size="md" />} label={APP.access[access]} permissionTone="ask" tabIndex={-1} />}
        <ComposerCardToolbarSpacer />
        {/* Round 36 (owner): no model named in the composer. */}
        <span className="n-send" data-k="sendbtn">
          <ComposerSendButton aria-label={L("전송", "Send")} disabled mode="send" tabIndex={-1} />
          <span className="n-send-on n-fade" data-k="send"><ComposerSendButton aria-label={L("전송", "Send")} mode="send" tabIndex={-1} /></span>
        </span>
      </ComposerCardToolbar>
    </ComposerCard>
  );
}

/** The visitor's own pointer (the system arrow). `children` ride with it (what is being dragged). */
export function Cursor({ children }: { children?: ReactNode }) {
  return (
    <div className="n-cursor n-fade" data-k="cursor" data-mv="">
      <div className="n-cursor-y" data-mv="">
        {children}
        <svg aria-hidden="true" height="22" viewBox="0 0 18 22" width="18"><path d="M2 1.5v16.2l4.3-3.9 2.9 6.6 2.7-1.2-2.9-6.5H15Z" fill="#111" stroke="#fff" strokeLinejoin="round" strokeWidth="1.3" /></svg>
      </div>
    </div>
  );
}
