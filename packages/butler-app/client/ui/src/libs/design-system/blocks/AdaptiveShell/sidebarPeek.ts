/** How long the pointer may be away from the peeked sidebar before it closes. */
export const PEEK_DISMISS_MS = 240;

export type SidebarPeekCloseReason = "pointer-left" | "pointer-outside" | "window-blur" | "escape" | "press-outside" | "disabled";

export interface SidebarPeekPoint { x: number; y: number }

export interface SidebarPeekControllerOptions {
  /** The sidebar element whose bounds keep the peek open. */
  sidebar: () => Element | null;
  /** The left-edge hover zone, or null while it is not rendered. */
  edge: () => Element | null;
  onChange: (open: boolean, reason?: SidebarPeekCloseReason) => void;
  /** `Infinity`: only a press outside, Escape or window blur closes it. */
  dismissMs?: number;
  setTimer?: (run: () => void, ms: number) => unknown;
  clearTimer?: (timer: unknown) => void;
}

/**
 * The sidebar peek's open/close logic, free of the DOM event wiring (useSidebarPeek adds that) and of
 * Electron. A carried drag opens the peek at the left edge. Other host-reported positions only
 * keep or dismiss it. The pointer leaving the sidebar or a host report from elsewhere arms a short
 * dismiss timer. Window blur, Escape and a press outside close at once.
 */
export function createSidebarPeekController({
  sidebar, edge, onChange, dismissMs = PEEK_DISMISS_MS, setTimer = (run, ms) => setTimeout(run, ms), clearTimer = (timer) => clearTimeout(timer as number),
}: SidebarPeekControllerOptions) {
  let open = false;
  let timer: unknown = null;
  const cancel = () => {
    if (timer !== null) clearTimer(timer);
    timer = null;
  };
  const close = (reason: SidebarPeekCloseReason) => {
    cancel();
    if (!open) return;
    open = false;
    onChange(false, reason);
  };
  const arm = (reason: SidebarPeekCloseReason) => {
    if (!open || timer !== null || dismissMs === Infinity) return;
    timer = setTimer(() => { timer = null; close(reason); }, dismissMs);
  };
  /** Opens the peek at the left-edge hover zone. */
  function show() {
    cancel();
    if (open) return;
    open = true;
    onChange(true);
  }
  const inside = (element: Element | null, point: SidebarPeekPoint) => {
    const rect = element?.getBoundingClientRect();
    return Boolean(rect && point.x >= rect.left && point.x <= rect.right && point.y >= rect.top && point.y <= rect.bottom);
  };
  /** A host-reported pointer position in window CSS pixels (e.g. while over a native page view). */
  function pointerAt(point: SidebarPeekPoint) {
    if (inside(sidebar(), point)) cancel();
    else arm("pointer-outside");
  }
  return {
    isOpen: () => open,
    /** A controlled owner changed the state: follow it without reporting back. */
    sync(next: boolean) {
      if (!next) cancel();
      open = next;
    },
    show,
    close,
    /** The pointer entered the sidebar: stay open. */
    pointerEnter: cancel,
    /** The pointer left the sidebar for another DOM surface. */
    pointerLeave: () => arm("pointer-left"),
    pointerAt,
    /** A drag the host carries is at this window position: the left edge opens the peek, as hovering there does. */
    carriedAt(point: SidebarPeekPoint) {
      if (inside(edge(), point)) show();
      else pointerAt(point);
    },
    /** The host says the pointer is over a surface the DOM cannot see (a native view). */
    pointerOutside: () => arm("pointer-outside"),
    dispose: cancel,
  };
}

export type SidebarPeekController = ReturnType<typeof createSidebarPeekController>;
