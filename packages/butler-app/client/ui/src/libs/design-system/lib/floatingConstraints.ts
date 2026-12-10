export const TITLEBAR_MENU_SIDE_OFFSET_PX = 18;

export function overlaySafeTopPx(): number {
  if (typeof document === "undefined") return 0;
  const top = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--overlay-safe-top"));
  return Number.isFinite(top) ? top : 0;
}

export function floatingContentCollisionPadding() {
  return { top: overlaySafeTopPx(), right: 8, bottom: 8, left: 8 };
}

export function clampToTitlebarSafeTop(top: number): number {
  return Math.max(top, overlaySafeTopPx());
}
