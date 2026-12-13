import type { LifecycleCopy } from "../../../../../../butler-i18n/src/lifecycle";
type State = { kind?: string; state?: string; stage?: string; theme?: "light" | "dark"; locale?: string; motion?: string; reducedMotion?: boolean; forceQuit?: boolean; failedStage?: string; copy: { ko: LifecycleCopy; en: LifecycleCopy } };
type Bridge = { state(): Promise<State>; action(action: string): void; onState(listener: (state: Partial<State>) => void): void; painted(): void; layout?(height: number): void };
const runtime = window as unknown as { butlerLifecycle?: Bridge; updateMark?: (theme: "light" | "dark", working: boolean, reduced: boolean) => void };

performance.mark("state_start");
const slots = Object.fromEntries(Array.from(document.querySelectorAll<HTMLElement>("[data-slot]"), (element) => [element.dataset.slot!, element]));
const rest = document.querySelector<SVGElement>('[data-slot="mark-rest"]')!;
const query = new URLSearchParams(location.search);
document.documentElement.style.setProperty("--ui-scale", query.get("scale") ?? "1");
let current = Object.fromEntries(query) as unknown as State;
const bridge = runtime.butlerLifecycle;
const classes = JSON.parse(document.documentElement.dataset.classes!);
const lineFrame = slots.line!.parentElement!;
const title = slots.title!;
const layout = () => bridge?.layout?.(Math.ceil(document.body.getBoundingClientRect().height));

function apply(next: Partial<State>) {
  current = { ...current, ...next };
  const { kind = "startup", state, stage = kind === "startup" ? "prepare" : "saving", theme = "light", locale = "en", failedStage, forceQuit } = current;
  const reduced = current.motion === "reduced" || current.reducedMotion === true || matchMedia("(prefers-reduced-motion: reduce)").matches;
  const copy = locale.startsWith("ko") ? current.copy.ko : current.copy.en;
  const c = kind === "startup" ? copy.startup : copy.quit;
  const failed = state === "error" || state === "failed";
  const slow = state === "slow" || state === "timeout";
  const force = kind === "quit" && forceQuit === true;
  const startupFailed = failed && kind === "startup";
  const working = !failed;
  document.documentElement.className = `theme-${theme}`;
  document.documentElement.lang = locale.startsWith("ko") ? "ko" : "en";
  document.documentElement.dataset.motion = reduced ? "reduced" : "auto";
  document.title = c.title;
  const values = {
    title: failed ? c.failed : c.title,
    line: failed ? "" : (c.stage as Record<string, string>)[stage],
    detail: failed ? kind === "startup" ? copy.startup.reason[failedStage === "screen" ? "screen" : ["data", "upgrade"].includes(failedStage ?? "") ? "data" : "service"] : force ? copy.quit.forceHint : "" : "",
    caption: slow && !force ? copy.slow : "",
    secondary: failed || kind === "quit" && slow ? copy.action.openLog : "",
    quit: startupFailed ? copy.action.quit : "",
    primary: startupFailed ? copy.action.retry : force && (failed || slow) ? copy.action.forceQuit : "",
  };
  for (const [name, value] of Object.entries(values)) {
    const element = slots[name]!;
    if (name === "line" && element.textContent !== value && !reduced && document.documentElement.dataset.painted === "true") {
      const outgoing = lineFrame.cloneNode(true) as HTMLElement;
      outgoing.removeAttribute("data-slot");
      outgoing.querySelector("[data-slot]")?.removeAttribute("data-slot");
      outgoing.setAttribute("aria-hidden", "true");
      outgoing.className = classes.outgoing;
      lineFrame.before(outgoing);
      outgoing.addEventListener("animationend", () => outgoing.remove(), { once: true });
      lineFrame.className = classes.incoming;
    }
    element.textContent = value ?? "";
    element.hidden = !value;
  }
  lineFrame.parentElement!.parentElement!.hidden = failed;
  slots.actions!.hidden = !values.secondary;
  title.setAttribute("role", failed ? "alert" : "heading");
  slots.primary!.className = force ? classes.destructive : classes.primary;
  if (force) { slots.primary!.setAttribute("aria-description", copy.quit.forceHint); slots.primary!.title = copy.quit.forceHint; }
  rest.setAttribute("color", rest.dataset[theme]!);
  rest.dataset.breathe = reduced && working ? "on" : "";
  runtime.updateMark?.(theme, working, reduced);
  layout();
  if (failed) (values.primary ? slots.primary : slots.secondary)!.focus();
}
slots.secondary!.onclick = () => bridge?.action("log");
slots.primary!.onclick = () => bridge?.action(current.kind === "quit" ? "force" : "retry");
slots.quit!.onclick = () => bridge?.action("quit");
document.onkeydown = (event) => { if (event.key === "Escape" && !slots.quit!.hidden) slots.quit!.click(); };
Object.assign(window, { lifecycleState: apply });
bridge?.onState(apply);
void (async () => {
  apply({ copy: JSON.parse(document.documentElement.dataset.copy!) });
  if (bridge) void bridge.state().then(apply);
  performance.mark("copy_ready");
  await document.fonts.ready;
  performance.mark("font_ready");
  layout();
  // Queue a task after this rendering opportunity, without an extra display interval.
  await new Promise<void>((done) => { requestAnimationFrame(() => setTimeout(done)); });
  document.documentElement.dataset.painted = "true";
  performance.mark("first_frame");
  bridge?.painted();
  const script = document.createElement("script");
  script.src = "mark.js";
  script.onload = () => apply({});
  document.body.append(script);
})();
