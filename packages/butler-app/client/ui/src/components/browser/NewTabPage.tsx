import { useEffect, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { faviconSrc, pageIconSrc } from "@/app/favicons";
import { useButlerStore } from "@/app/store";
import { Button, ButlerThinkingMark, EmptyLine, StartGrid, StartPage, StartPageCard, StartSection, StartSiteTile } from "@/butler-ds";
import { relativeTimeSince } from "@/lib/relativeTime";
import { openLibrary } from "../library/libraryNav";
import { browserCall } from "./browserBridge";
import { openHistory } from "./historyApi";
import { useLibraryPage } from "./libraryStore";
import { shortcuts, useFoundPages, useFrequentSites, useRecentPages, visitHost } from "./newTabData";

export function NewTabPage({ tabId, sessionId }: { tabId?: string; sessionId?: string }) {
  useAppLocale();
  const copy = appCopy.browser;
  const bookmarks = useLibraryPage("bookmark");
  const frequent = useFrequentSites();
  const recent = useRecentPages();
  const found = useFoundPages(sessionId);
  const bookmarksStarted = useRef(false);
  const [bookmarksReady, setBookmarksReady] = useState(false);
  useEffect(() => {
    if (bookmarks.loading) bookmarksStarted.current = true;
    else if (bookmarksStarted.current) setBookmarksReady(true);
  }, [bookmarks.loading]);
  const ready = frequent && recent && found && bookmarksReady;
  const tiles = frequent ? shortcuts(bookmarks.items, frequent) : [];
  const go = (url: string) => void browserCall("navigate", { id: tabId, value: url });
  if (!ready) return null;
  // PageCard provides the scroller for the start page.
  return (
    <StartPage sparse={!recent.length && !found.length}>
      {tiles.length > 0 && <StartSection>
        <StartGrid kind="tiles">{tiles.map(tile => "url" in tile
          ? <StartSiteTile key={tile.key} title={tile.title} iconSrc={tile.icon} onOpen={() => go(tile.url)} />
          : <StartSiteTile key={tile.key} title={tile.title} folder={tile.pages}
            onOpen={() => openLibrary({ section: "bookmark", group: tile.group })} />)}</StartGrid>
      </StartSection>}
      {recent.length > 0 && <StartSection title={copy.continueWith} action={<Button size="xs" variant="ghost" onClick={() => openHistory()}>{copy.historyLink}</Button>}>
        <StartGrid kind="pages">{recent.map(page => <StartPageCard key={page.id} title={page.title} host={visitHost(page.url)}
          age={relativeTimeSince(Math.max(0, (Date.now() - page.lastVisit) / 1000))} dateTime={new Date(page.lastVisit).toISOString()}
          iconSrc={pageIconSrc(page.favicon, page.url)} previewSrc={page.preview ?? undefined} onOpen={() => go(page.url)} />)}</StartGrid>
      </StartSection>}
      {found.length > 0 && <StartSection title={copy.butlerFound} mark={<ButlerThinkingMark state="idle" size="md" />}>
        <StartGrid kind="finds">{found.map(page => <StartPageCard key={page.url} size="lg" title={page.title} host={visitHost(page.url)}
          iconSrc={pageIconSrc(page.favicon, page.url) ?? faviconSrc(page.url)} previewSrc={page.preview ?? undefined} note={page.note ?? undefined}
          source={{ label: page.conversation.title, title: `${copy.openConversation}: ${page.conversation.title}`,
            onOpen: () => useButlerStore.getState().openSession(page.conversation.id) }}
          onOpen={() => go(page.url)} />)}</StartGrid>
      </StartSection>}
      {!tiles.length && !recent.length && !found.length && <EmptyLine message={bookmarks.failed ? copy.failed : copy.emptyLibrary} />}
    </StartPage>
  );
}
