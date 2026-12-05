// Round 36 (owner 2026-12-05: the scroll-stepped scenes were worse than none; show the
// board registering and moving cards as one small animation). A scene's window plays by itself while it is on screen,
// from `from` to `end`, rests, and starts again. The lines beside it stay fully readable; the one the window is showing
// is marked (`is-on`), and the scene's `data-step` follows it (the zoomed view pans by it). Under reduced motion the
// window rests on its end state and no line is marked.
import "@/butler-ds/tokens.css";
import { useCallback, useEffect, useRef } from "react";
import { useSiteTheme } from "../../ds/web/hooks/useSiteTheme";
import type { Player } from "../round22/engine";
import { CARRY_MARKS, CarrySim } from "../round22/CarrySim";
import { Guard } from "../round22/Guard";
import { PROJECT_MARKS, ProjectSim } from "../round22/ProjectSim";
import "../round22/sim.css";

const nothing = () => undefined;
const REST = 2600;

function useAutoPlay(pin: string, marks: Record<string, number>, from: string | null, beats: (string | null)[], end: string) {
  const frame = useRef<HTMLDivElement | null>(null);
  const state = useRef<{ player: Player | null; visible: boolean; running: boolean; timers: number[] }>({ player: null, visible: false, running: false, timers: [] });
  const at = (name: string | null) => (name ? marks[name] ?? 0 : 0);
  const show = useCallback((step: number) => {
    const scene = document.querySelector<HTMLElement>(`[data-pin="${pin}"]`);
    if (!scene) return;
    scene.dataset.step = String(step);
    scene.querySelectorAll<HTMLElement>(".r-play").forEach((view) => { view.dataset.step = String(step); });
    scene.querySelectorAll(".r-pin-step, .r-point").forEach((line, index) => line.classList.toggle("is-on", index === step));
  }, [pin]);
  const run = useCallback(() => {
    const now = state.current;
    if (!now.player || !now.visible || now.running) return;
    // Round 41: a scroll-driven opening (fly.ts) holds the scene until it has put the window together.
    if (frame.current?.closest(".r-fly[data-fly]:not([data-fly-done])")) return;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) { now.player.seek(at(end)); show(-1); return; }
    now.running = true;
    const start = at(from);
    now.player.seek(start);
    now.player.playTo(at(end));
    now.timers = beats.map((beat, index) => window.setTimeout(() => show(index), Math.max(0, at(beat) - start)));
    now.timers.push(window.setTimeout(() => { now.running = false; run(); }, at(end) - start + REST));
  }, [show]);
  useEffect(() => {
    const element = frame.current;
    if (!element) return undefined;
    const now = state.current;
    const observer = new IntersectionObserver((entries) => { for (const entry of entries) { now.visible = entry.isIntersecting; if (now.visible) run(); } }, { threshold: 0.35 });
    // The frame that shows the window is watched, not the window: a zoomed window is mostly outside its frame.
    observer.observe(element.closest<HTMLElement>(".r-desk") ?? element);
    document.addEventListener("r-fly-release", run);
    // The opening took the scene back (scrolled above it): stop, and show the first state again.
    const hold = () => { if (!element.closest(".r-fly")) return; now.timers.forEach((timer) => clearTimeout(timer)); now.timers = []; now.running = false; now.player?.pause(); now.player?.seek(at(from)); show(-1); };
    document.addEventListener("r-fly-hold", hold);
    return () => { observer.disconnect(); document.removeEventListener("r-fly-release", run); document.removeEventListener("r-fly-hold", hold); now.timers.forEach((timer) => clearTimeout(timer)); };
  }, [run]);
  const control = useCallback((made: Player | null) => { state.current.player = made; if (made) { made.seek(at(from)); run(); } }, [run]);
  return { frame, control };
}

/** The project board. `beats`: the mark each line starts at (null: the scene's start). */
export function AutoBoard({ pin, from, beats, end }: { pin: string; from: string; beats: (string | null)[]; end: string }) {
  const theme = useSiteTheme() ?? "light";
  const { frame, control } = useAutoPlay(pin, PROJECT_MARKS, from, beats, end);
  return (
    <div className={`theme-${theme} n-window s-window`} data-rest="" data-size="wide" ref={frame}>
      <Guard><ProjectSim bar={null} control={control} onEnded={nothing} playing={false} size="wide" still={false} /></Guard>
    </div>
  );
}

/** A long piece of work handed to a 작업 (the 맡기기 page). */
export function AutoCarry({ pin, beats, end }: { pin: string; beats: (string | null)[]; end: string }) {
  const theme = useSiteTheme() ?? "light";
  const { frame, control } = useAutoPlay(pin, CARRY_MARKS, null, beats, end);
  return (
    <div className={`theme-${theme} n-window s-window`} data-size="desktop" ref={frame}>
      <Guard><CarrySim bar={null} control={control} onEnded={nothing} playing={false} size="desktop" still={false} /></Guard>
    </div>
  );
}
