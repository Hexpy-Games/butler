// Round 41 (owner 2026-12-05): the project section's opening, driven by the scroll.
// One number (how far the section's track has passed the screen, 0 to 1) places everything, so it runs backwards
// as well as forwards and nothing is timed:
//   - the desk's colour starts enlarged well past the screen and comes down to its frame;
//   - the heading and its paragraph stand on it, then rise to their place over the board and stay (never faded;
//     only the heading changes size);
//   - the dashboard window arrives large from below, lying back, and keeps standing up the whole way in: the board
//     is put together on it while it moves (owner, fourth note: not "arrive, then tilt");
//   - the board's lanes come in from in front of the screen and from both sides, turned in depth, and settle one
//     after another; then their cards, from the near side. All are drawn from one vanishing point and cast a
//     shadow while in the air (owner, second and third notes: real depth, weight, nothing flighty);
//   - only when everything has settled is the board released to play by itself (AutoScene waits for
//     `data-fly-done`); scrolling back above that point stops it and puts it back to its first state.
// Wide screens only, and not under reduced motion: otherwise the section stays the plain one.
const section = document.querySelector<HTMLElement>(".r-fly");
const wide = matchMedia("(min-width: 901px) and (min-height: 560px) and (prefers-reduced-motion: no-preference)");

if (section) {
  const track = section.querySelector<HTMLElement>(".r-fly-track")!;
  const head = section.querySelector<HTMLElement>(".r-fly-head")!;
  const view = section.querySelector<HTMLElement>(".r-play")!;
  const ground = section.querySelector<HTMLElement>(".r-fly-bg")!;
  const shot = section.querySelector<HTMLElement>(".s-shot")!;
  const clamp = (value: number) => Math.min(1, Math.max(0, value));
  const span = (p: number, from: number, to: number) => clamp((p - from) / (to - from));
  const out = (t: number) => 1 - (1 - t) ** 3;
  const inOut = (t: number) => (t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2);

  interface Piece { el: HTMLElement; from: number; to: number; x: number; y: number; z: number; rx: number; ry: number; cx: number; cy: number }
  let pieces: Piece[] = [];
  const title = head.querySelector<HTMLElement>("h2")!;
  let frame = 0, live = false, done = false, shown = -1, measured = "", size = 0, stale = false;

  /**
   * The board's parts, once the window has drawn them: lanes left to right, then each lane's cards top to bottom.
   * Every part is projected from one point (the middle of the window), so the whole board shares one depth: a part
   * near the viewer is large and pushed outward from that point, and comes in toward its place as it recedes.
   */
  const collect = () => {
    const sim = section.querySelector<HTMLElement>(".n-sim");
    const all0 = [...section.querySelectorAll<HTMLElement>('.n-board [data-slot="kanban-lane"], .n-board [data-kanban-item]')];
    const lanes = [...section.querySelectorAll<HTMLElement>('.n-board [data-slot="kanban-lane"]')];
    if (!sim || !lanes.length) return;
    for (const piece of pieces) if (!all0.includes(piece.el)) { piece.el.style.transform = ""; piece.el.style.opacity = ""; piece.el.style.boxShadow = ""; }
    const cards = lanes.flatMap((lane) => [...lane.querySelectorAll<HTMLElement>("[data-kanban-item]")]);
    const all = [...lanes, ...cards];
    const keep = shot.style.transform;
    shot.style.transform = "none";
    for (const el of all) el.style.transform = "none";
    const base = sim.getBoundingClientRect(), scale = base.width / sim.offsetWidth || 1;
    const point = { x: sim.offsetWidth / 2, y: sim.offsetHeight * 0.46 };
    const place = (el: HTMLElement) => {
      const box = el.getBoundingClientRect();
      const ox = point.x - (box.left - base.left) / scale, oy = point.y - (box.top - base.top) / scale;
      el.style.transformOrigin = `${ox}px ${oy}px`;
      return { cx: el.offsetWidth / 2 - ox, cy: el.offsetHeight / 2 - oy };
    };
    pieces = [
      // The lanes: tall slabs from in front and below (as the window comes; from above they would cross the heading),
      // fanned out to both sides and turned toward the middle.
      ...lanes.map((el, index) => { const side = index - (lanes.length - 1) / 2, at = 0.34 + index * 0.045; return { el, from: at, to: at + 0.22, x: side * 300, y: 340, z: 820, rx: 52, ry: side * -20, ...place(el) }; }),
      // Their cards: lane by lane, top to bottom, from the near side and below, alternately from left and right.
      ...cards.map((el, index) => { const side = index % 2 ? 1 : -1, at = 0.54 + (index / Math.max(1, cards.length)) * 0.14; return { el, from: at, to: at + 0.14, x: side * 220, y: 200, z: 820, rx: 54, ry: side * 26, ...place(el) }; }),
    ];
    shot.style.transform = keep;
    measured = `${innerWidth}x${innerHeight}`;
  };

  // Measured once per viewport size (and never while it plays): the heading's size, where it rests, how far the
  // colour starts out.
  let lift = 0, tall = 0, cover = 1;
  const KEPT = 0.58 / 1.2;
  const eyebrow = head.querySelector<HTMLElement>(".r-eyebrow");
  const measure = () => {
    title.style.fontSize = ""; title.style.transform = "";
    size = parseFloat(getComputedStyle(title).fontSize);
    // The heading is laid out at its largest and only scaled from there, so nothing is laid out again as it moves.
    title.style.fontSize = `${size * 1.2}px`;
    tall = title.offsetHeight;
    const stick = head.parentElement!;
    lift = stick.clientHeight / 2 - (76 + (view.offsetTop - 76) / 2);
    cover = Math.max(innerWidth / view.offsetWidth, innerHeight / view.offsetHeight) * 2.6;
  };
  const clear = () => {
    for (const el of [head, ground, shot, title, eyebrow, ...pieces.map((piece) => piece.el)]) { if (!el) continue; el.style.transform = ""; el.style.opacity = ""; el.style.boxShadow = ""; }
    title.style.fontSize = ""; size = 0;
  };
  /** Everything at rest, exactly as the plain section draws it: no transform or layer is left on the window. */
  const settle = () => {
    for (const piece of pieces) { piece.el.style.transform = ""; piece.el.style.opacity = ""; piece.el.style.boxShadow = ""; piece.el.style.transformOrigin = ""; }
    pieces = [];
    shot.style.transform = ""; shot.style.opacity = "";
    ground.style.transform = "none";
    place(1);
  };
  const place = (rise: number) => {
    const k = 1 - rise * (1 - KEPT), gap = (1 - k) * tall;
    title.style.transform = `scale(${k})`;
    if (eyebrow) eyebrow.style.transform = `translate3d(0, ${gap}px, 0)`;
    head.style.transform = `translate3d(0, ${-rise * lift - gap / 2}px, 0)`;
  };

  const draw = () => {
    frame = 0;
    if (!live) return;
    const box = track.getBoundingClientRect();
    const target = clamp(-box.top / Math.max(1, box.height - innerHeight));
    // Put together and released: nothing here runs while the board plays (owner 2026-12-06: it stuttered). Only a
    // scroll back above the release point takes it apart again.
    if (done) {
      if (target >= 0.88) { shown = target; return; }
      done = false; section.removeAttribute("data-fly-done"); document.dispatchEvent(new Event("r-fly-hold")); stale = true; shown = 0.88;
      setTimeout(() => { stale = true; ask(); }, 300);
    }
    if (!size || measured !== `${innerWidth}x${innerHeight}`) { measure(); stale = true; }
    if (stale || !pieces.length) { stale = false; collect(); }
    // The scene follows the scroll with a little weight, so it never jerks.
    const p = shown < 0 || Math.abs(target - shown) < 0.0006 ? target : shown + (target - shown) * 0.14;
    shown = p;
    if (p !== target) ask();
    // Released only once everything is down.
    if (p >= 0.9 && pieces.length) {
      done = true; settle();
      section.removeAttribute("data-fly-parts"); section.setAttribute("data-fly-done", "");
      document.dispatchEvent(new Event("r-fly-release"));
      return;
    }
    // The colour: from well past the screen down to its frame.
    ground.style.transform = `scale(${cover + (1 - cover) * inOut(span(p, 0.04, 0.6))})`;
    // The heading and its paragraph: large in the middle, then up to their place over the board, where they stay.
    place(inOut(span(p, 0.05, 0.32)));
    // The window: large and lying back, from below. It is in place early enough to be built on, and keeps
    // standing up until the last card is down: one movement, never "arrive, then tilt".
    const t = span(p, 0.14, 0.86), come = out(t), lean = 64 * (1 - t) ** 1.6;
    shot.style.opacity = String(clamp(span(p, 0.14, 0.18)));
    shot.style.transform = `perspective(1500px) translate3d(0, ${(1 - come) * innerHeight * 1.25}px, 0) rotateX(${lean}deg) scale(${1 + (1 - come) * 1.9})`;
    // The parts: each travels the whole way in view (slow off, slow on) and settles in order. No bounce, no spin.
    for (const piece of pieces) {
      const t = span(p, piece.from, piece.to), rest = 1 - inOut(t), turn = 1 - out(t);
      piece.el.style.opacity = String(clamp(t * 7));
      piece.el.style.boxShadow = t > 0 && t < 1 ? `0 ${30 + rest * 60}px ${40 + rest * 90}px rgb(20 24 60 / ${0.1 + rest * 0.22})` : "";
      piece.el.style.transform = t >= 1 ? "" : `perspective(1300px) translate3d(${piece.x * rest}px, ${piece.y * rest}px, ${piece.z * rest}px) translate(${piece.cx}px, ${piece.cy}px) rotateX(${piece.rx * turn}deg) rotateY(${piece.ry * turn}deg) translate(${-piece.cx}px, ${-piece.cy}px)`;
    }
    section.toggleAttribute("data-fly-parts", pieces.length > 0);
  };
  const ask = () => { if (!frame) frame = requestAnimationFrame(draw); };

  const set = () => {
    live = wide.matches;
    section.toggleAttribute("data-fly", live);
    if (!live) { section.removeAttribute("data-fly-parts"); clear(); document.dispatchEvent(new Event("r-fly-release")); } else ask();
  };
  wide.addEventListener("change", set);
  addEventListener("scroll", ask, { passive: true });
  addEventListener("resize", () => { size = 0; if (done) { measure(); place(1); } ask(); });
  // The window is drawn by a client script: look again until its parts are there.
  const wait = setInterval(() => { if (pieces.length || done) clearInterval(wait); else ask(); }, 300);
  set();
}
export {};
