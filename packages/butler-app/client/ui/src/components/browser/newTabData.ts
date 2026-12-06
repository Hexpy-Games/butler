import { useEffect, useMemo, useState } from "react";
import { api } from "@/app/api";
import { faviconSrc, pageIconSrc } from "@/app/favicons";
import { useBrowserState } from "./browserBridge";
import type { LibraryItem } from "./libraryStore";

const CONTINUE = 4;
const SHORTCUTS = 10;

interface HistoryPage {
  url: string;
  title: string;
  favicon: string;
}

interface FrequentSite extends HistoryPage {
  host: string;
}

interface RecentPage extends HistoryPage {
  id: number;
  lastVisit: number;
  preview: string | null;
}

interface FoundPage extends HistoryPage {
  preview: string | null;
  note: string | null;
  conversation: { id: string; title: string };
}

function useHistoryItems<T>(path: string, openKey?: string) {
  const [items, setItems] = useState<T[]>();
  useEffect(() => {
    let active = true;
    void api<{ items: T[] }>(path).then(
      (data) => { if (active) setItems(data.items); },
      () => { if (active) setItems([]); },
    );
    return () => { active = false; };
  }, [path, openKey]);
  return items;
}

export function useFrequentSites() {
  return useHistoryItems<FrequentSite>(`/browser-history/frequent?limit=${SHORTCUTS}`);
}

export function useRecentPages() {
  const tabs = useBrowserState((state) => state.tabs);
  const { urls, count, key } = useMemo(() => {
    const open = tabs.filter((tab) => tab.owner === "mine" && tab.url).map((tab) => tab.url);
    const urls = new Set(open);
    return { urls, count: open.length, key: JSON.stringify([...urls].sort()) };
  }, [tabs]);
  const items = useHistoryItems<RecentPage>(`/browser-history/recent-pages?limit=${CONTINUE + count}`, key);
  return items?.filter((item) => !urls.has(item.url)).slice(0, CONTINUE);
}

export function useFoundPages(sessionId?: string) {
  const query = new URLSearchParams({ limit: "6" });
  if (sessionId) query.set("exclude_session", sessionId);
  return useHistoryItems<FoundPage>(`/browser-history/found?${query}`);
}

export function visitHost(url: string) {
  return URL.canParse(url) ? new URL(url).hostname.replace(/^www\./u, "") : url;
}

type FolderTile = { key: string; title: string; group?: string; pages: { name: string; icon?: string }[] };
type Shortcut = FolderTile | { key: string; title: string; url: string; icon?: string };

export function shortcuts(bookmarks: LibraryItem[], sites: FrequentSite[]): Shortcut[] {
  const tiles: Shortcut[] = [];
  const folders = new Map<string, FolderTile>();
  for (const item of bookmarks) {
    const icon = faviconSrc(item.url);
    if (!item.folder) {
      tiles.push({ key: item.id, title: item.title, url: item.url, icon });
      continue;
    }
    let folder = folders.get(item.folder);
    if (!folder) {
      folder = { key: `folder:${item.folder}`, title: item.folder, group: item.group ?? undefined, pages: [] };
      folders.set(item.folder, folder);
      tiles.push(folder);
    }
    folder.pages.push({ name: item.title, icon });
  }
  for (const site of sites) {
    tiles.push({ key: `site:${site.host}`, title: site.host, url: site.url, icon: pageIconSrc(site.favicon, site.url) });
  }
  return tiles.slice(0, SHORTCUTS);
}
