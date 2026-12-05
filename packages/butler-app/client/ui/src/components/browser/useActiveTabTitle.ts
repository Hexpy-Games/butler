import { appCopy } from "@/app/copy";
import { useBrowserState } from "./browserBridge";

function hostOf(url: string) {
  try { return new URL(url).host; } catch { return ""; }
}

/** The Browser view's titlebar title: the active tab's page title, else its host, else 새 탭; 브라우저 with no tab. */
export function useActiveTabTitle(): string {
  return useBrowserState((state) => {
    const tab = state.tabs.find((item) => item.id === state.activeId);
    return tab ? tab.title.trim() || hostOf(tab.url) || appCopy.browser.newTab : appCopy.browser.title;
  });
}
