import type { BrowserTab } from "./browserBridge";

export function tabAt(strip: HTMLElement, target: EventTarget, tabs: BrowserTab[]) {
  const node = (target as Element).closest('[role="tab"]');
  // A folded group keeps its tabs mounted but inert; `tabs` lists only the tabs the strip shows.
  const shown = [...strip.querySelectorAll('[role="tab"]')].filter((tab) => !tab.closest("[inert]"));
  return node ? tabs[shown.indexOf(node)] : undefined;
}
