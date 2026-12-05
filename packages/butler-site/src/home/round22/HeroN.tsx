// PROPOSAL (round 22) "맡겨만 주세요.": the page opens on the ink and the logo alone. When the logo has been drawn and
// glides to its place at the headline's left, the rest lands together as one entrance: headline, category line,
// buttons, tabs and the app window. After that only the simulation moves.
import "@/butler-ds/tokens.css";
import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { ProposalLocale } from "../content";
import { ThemeScope, useMedia } from "./site";
import { useSiteTheme } from "../../ds/web/hooks/useSiteTheme";
import "./sim.css";
import { Stage } from "./Stage";
// Round 18: the site's own copy of the wallpaper renderer (it can clear the middle of the print; see wallpaper/).
import { RISO_INTRO_TIMELINE_S as T, Wallpaper, createWallpaperIntroTimeline, type WallpaperContentRect, type WallpaperEngine, type WallpaperSource } from "./wallpaper";

const RISO_PRINT: WallpaperSource = { kind: "live", module: "butler.riso-print" };
/** Small text sits on clear paper: the print's keep-out edge is soft, so the box is roomy. */
const PAPER = { top: 12, right: 150, bottom: 30, left: 150 };
const PAPER_NARROW = { top: 8, right: 12, bottom: 16, left: 12 };
const START_TIMEOUT_MS = 1500;
/** The hero lands as the drawn mark leaves the middle of the screen for its place (it arrives with the headline). */
const ENTER_AT = T.glide[0] + 0.2;

/** `rushed`: the visitor scrolled before the opening had finished, so everything is simply there. */
interface Seen { ink: boolean; mark: boolean; stage: boolean; still: boolean; rushed?: boolean }

function useOpening() {
  const timeline = useMemo(() => createWallpaperIntroTimeline("full"), []);
  const [seen, setSeen] = useState<Seen>({ ink: false, mark: false, stage: false, still: false });
  const rush = useRef<() => void>(() => undefined);
  const rushed = useRef(false);
  useEffect(() => {
    const timers: number[] = [];
    const at = (seconds: number, change: (seen: Seen) => Seen) => { timers.push(window.setTimeout(() => setSeen(change), Math.max(0, (seconds - timeline.now()) * 1000))); };
    const play = (kind: "full" | "still" | "fallback") => {
      if (kind !== "full") { timeline.handoff(); return setSeen({ ink: true, mark: true, stage: true, still: true }); }
      setSeen((now) => ({ ...now, ink: true }));
      at(ENTER_AT, (now) => ({ ...now, stage: true }));
      at(T.dom.mark, (now) => ({ ...now, mark: true }));
      timers.push(window.setTimeout(() => timeline.handoff(), Math.max(0, (T.end - timeline.now()) * 1000)));
    };
    const unsubscribe = timeline.subscribe((event) => { if (event.type === "start") play(event.kind); });
    const started = timeline.started();
    if (started) play(started);
    const fallback = window.setTimeout(() => { if (timeline.started() === null && !document.hidden) timeline.start("still"); }, START_TIMEOUT_MS);
    // The visitor is already scrolling: the opening ends here. The print is whole at once and the hero is simply in
    // place, so the ink can start making room under the very first scrolled frame.
    rush.current = () => {
      if (rushed.current) return;
      rushed.current = true;
      for (const timer of timers) window.clearTimeout(timer);
      if (timeline.started() === null) timeline.start("still");
      // Straight to the dried print (the mark it was drawing belongs to the headline, which is moving now), then let go.
      timeline.skip();
      timeline.handoff();
      setSeen({ ink: true, mark: true, stage: true, still: window.matchMedia("(prefers-reduced-motion: reduce)").matches, rushed: true });
    };
    return () => { unsubscribe(); window.clearTimeout(fallback); for (const timer of timers) window.clearTimeout(timer); };
  }, [timeline]);
  useEffect(() => () => timeline.dispose(), [timeline]);
  return { timeline, seen, rush };
}

/** The static words' box (the ink keeps it clear) and the mark's place (where the drawn mark settles). */
function useWords(wide: boolean) {
  const [layout, setLayout] = useState<{ card: WallpaperContentRect; slot: { x: number; y: number; size: number } } | null>(null);
  useEffect(() => {
    const words = document.getElementById("n-words"), mark = document.getElementById("n-mark");
    if (!words || !mark) return undefined;
    const pad = wide ? PAPER : PAPER_NARROW;
    const measure = () => {
      const box = words.getBoundingClientRect(), slot = mark.getBoundingClientRect();
      setLayout({ card: { x: box.left - pad.left, y: box.top - pad.top, width: box.width + pad.left + pad.right, height: box.height + pad.top + pad.bottom },
        slot: { x: slot.left + slot.width / 2, y: slot.top + slot.height / 2, size: slot.width } });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(words);
    window.addEventListener("resize", measure);
    void document.fonts.ready.then(measure);
    return () => { observer.disconnect(); window.removeEventListener("resize", measure); };
  }, [wide]);
  return layout;
}

export function HeroN(_: { locale: ProposalLocale }) {
  const wide = useMedia("(width > 700px)");
  const theme = useSiteTheme() ?? "light";
  const { timeline, seen, rush } = useOpening();
  const [engine, setEngine] = useState<WallpaperEngine | null>(null);
  const layout = useWords(wide);
  const hero = useMemo(() => document.getElementById("n-hero")!, []);
  const wall = useMemo(() => document.getElementById("n-wall")!, []);
  const stage = useMemo(() => document.getElementById("n-stage")!, []);
  useEffect(() => { if (layout) timeline.setLayout(layout); }, [layout, timeline]);
  // The app's theme scope for the two places this island draws into.
  useEffect(() => { for (const place of [wall, stage]) { place.classList.remove("theme-light", "theme-dark"); place.classList.add(`theme-${theme}`); } }, [theme, wall, stage]);
  // `data-in` is the one cue of the entrance (`data-stage` is the same moment, kept for the capture scripts).
  useEffect(() => {
    hero.toggleAttribute("data-ink", seen.ink); hero.toggleAttribute("data-mark", seen.mark); hero.toggleAttribute("data-still", seen.still || Boolean(seen.rushed));
    if (seen.stage) { hero.dataset.in = ""; hero.dataset.stage = ""; hero.dataset.inAt ??= String(Math.round(performance.now())); }
  }, [hero, seen]);
  const [onScreen, setOnScreen] = useState(true);
  // Scrolled away, the hero runs nothing at all (see `data-rest` in hero-n.css).
  useEffect(() => { hero.toggleAttribute("data-rest", !onScreen); }, [hero, onScreen]);
  // The sheet stays where it is; this is everything that follows the scroll. The hero's words and window go up with
  // the page and the ink leaves the sheet: `amount` runs 0 to 1 over the first 0.8 screen (fast at first, so the ink
  // is seen leaving as soon as the hero starts to rise; the last of it is gone as section 1 settles). From there the
  // page is bare paper and the print is not drawn at all, until the closing words come: there the ink returns the
  // same way backwards, around them. The clear paper grows from the paper the hero's words already have, and shrinks
  // back onto the closing words'.
  useEffect(() => {
    if (!engine) return undefined;
    const words = document.getElementById("n-words"), closing = [...document.querySelectorAll<HTMLElement>("[data-closing-words]")];
    const close = document.getElementById("download"), first = document.getElementById("s1");
    const calm = window.matchMedia("(prefers-reduced-motion: reduce)");
    const pad = wide ? PAPER : PAPER_NARROW;
    // The closing words have no plate of their own under them, so their keep-out is a little roomier than the hero's.
    const room = wide ? { top: 56, right: 120, bottom: 56, left: 120 } : { top: 40, right: 12, bottom: 40, left: 12 };
    type Box = { x: number; y: number; width: number; height: number };
    let frame = 0, wordsAt: Box | null = null, closingAt: Box | null = null, firstAt: Box | null = null, narrowScreen = false, closeTop = Number.POSITIVE_INFINITY, bottom = 0, resting = false;
    // In the page's coordinates, so nothing is measured while scrolling.
    const box = (elements: HTMLElement[], room: typeof pad): Box | null => {
      if (elements.length === 0) return null;
      const rects = elements.map((element) => element.getBoundingClientRect());
      const left = Math.min(...rects.map((rect) => rect.left)), top = Math.min(...rects.map((rect) => rect.top));
      const right = Math.max(...rects.map((rect) => rect.right)), bottom = Math.max(...rects.map((rect) => rect.bottom));
      return { x: left - room.left, y: top + window.scrollY - room.top, width: right - left + room.left + room.right, height: bottom - top + room.top + room.bottom };
    };
    const apply = () => {
      frame = 0;
      const y = window.scrollY, height = window.innerHeight, width = document.documentElement.clientWidth;
      if (y > 1) rush.current();
      setOnScreen(y < hero.offsetHeight - 80);
      const t = Math.min(1, Math.max(0, y / (height * 0.8)));
      // The ink comes back once the last section has gone up (the closing section starts with open paper for it), and
      // is all there by the time the closing words are in place.
      // (The closing section starts with 0.3 screen of open paper: the ink is all back exactly as the page comes to rest.)
      const b = Math.min(1, Math.max(0, (height * 0.3 - (closeTop - y)) / (height * 0.6)));
      // Fast at first: the paper is clear under the place section 1's first line arrives at before it gets there (a
      // phone's line is nearly as wide as the sheet, so more of it). Then a slow tail: the dense blots toward the
      // corners shrink away while the section rises, and the last of them is gone as it settles.
      const early = width <= 760 ? 0.82 : 0.68, k = Math.min(1, Math.max(0, (t - 0.2) / 0.8));
      const gone = early * (1 - (1 - Math.min(1, t / 0.28)) ** 2.2) + (1 - early) * k * k * (3 - 2 * k);
      let amount = gone * (1 - b) ** 3;
      // Reduced motion: the print does not move. It is one of two stills, the print and the bare paper.
      if (calm.matches) amount = amount > 0.5 ? 1 : 0;
      // Where the clear paper grows from: the hero words' own clear paper where it lay at the top of the page, or the
      // closing words' where they come to rest at the end of it.
      const seat = closeTop - y < height && closingAt ? { box: closingAt, y: closingAt.y - bottom } : wordsAt ? { box: wordsAt, y: wordsAt.y } : null;
      const from = seat ? [seat.box.x + seat.box.width / 2, seat.y + seat.box.height / 2, seat.box.width / 2, Math.max(60, seat.box.height / 2)] as const : [width / 2, height * 0.3, width * 0.3, height * 0.2] as const;
      // Bare paper has nothing to draw: the print stops altogether (no keyframes, no timers) until the ink is due back.
      const bare = amount >= 0.9995;
      if (!bare && resting) { resting = false; engine.setMotion("auto", false); }
      engine.setClear({ amount: bare ? 1 : amount, from });
      // On a narrow screen section 1's title is already on the first screen, under the hero: the print keeps it clear too.
      const near = narrowScreen && wordsAt && firstAt && firstAt.y - y < height ? { x: Math.min(wordsAt.x, firstAt.x), y: wordsAt.y, width: Math.max(wordsAt.x + wordsAt.width, firstAt.x + firstAt.width) - Math.min(wordsAt.x, firstAt.x), height: firstAt.y + firstAt.height - wordsAt.y } : wordsAt;
      const at = near && near.y + near.height - y > -60 ? near : closingAt && closingAt.y - y < height * 1.3 ? closingAt : null;
      engine.setContentRect(at ? { x: at.x, y: at.y - y, width: at.width, height: at.height } : null);
      if (bare && !resting) { resting = true; engine.setMotion("paused", false); }
    };
    const measure = () => {
      const y = window.scrollY;
      wordsAt = box(words ? [words] : [], pad); closingAt = box(closing, room);
      firstAt = box(first ? [first] : [], pad);
      narrowScreen = document.documentElement.clientWidth <= 700;
      closeTop = close ? close.getBoundingClientRect().top + y : Number.POSITIVE_INFINITY;
      bottom = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
      apply();
    };
    const onScroll = () => { if (!frame) frame = window.requestAnimationFrame(apply); };
    measure();
    const observer = new ResizeObserver(measure);
    if (words) observer.observe(words);
    observer.observe(document.body);
    window.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("resize", measure);
    calm.addEventListener("change", apply);
    return () => { observer.disconnect(); window.removeEventListener("scroll", onScroll); window.removeEventListener("resize", measure); calm.removeEventListener("change", apply); window.cancelAnimationFrame(frame); engine.setMotion("auto", false); };
  }, [engine, hero, rush, wide]);
  return (
    <ThemeScope>
      {createPortal(<Wallpaper intro={timeline} onEngine={setEngine} onError={(error) => console.error("wallpaper", error.reason, error.message)} scope="container" source={RISO_PRINT} />, wall)}
      {createPortal(<Stage active={seen.stage && onScreen} size="desktop" still={seen.still} />, stage)}
    </ThemeScope>
  );
}
