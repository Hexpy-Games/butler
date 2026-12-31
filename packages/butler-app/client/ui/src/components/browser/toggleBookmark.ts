import { appCopy } from "@/app/copy";
import { notifyStatus } from "@/app/notifications";
import type { BrowserTab } from "./browserBridge";
import { deleteLibrary, saveLibrary, type LibraryItem } from "./libraryStore";

export function toggleBookmark(tab: BrowserTab, bookmark?: LibraryItem) {
  const save = bookmark ? deleteLibrary(bookmark.id) : saveLibrary({ id: crypto.randomUUID(), kind: "bookmark", title: tab.title || tab.url, url: tab.url, capturedAt: new Date().toISOString() });
  void save.catch(() => notifyStatus(appCopy.browser.failed, { tone: "error" }));
}
