import { useState } from "react";
import { Bookmark, DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuSub, DropdownMenuSubContent, DropdownMenuSubTrigger, Folder, DropdownMenuTrigger, IconButton, Typo } from "@/butler-ds";
import { appCopy } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { useLibraryPage, type LibraryItem } from "./libraryStore";
import { openLibraryItem } from "./LibraryItemCard";
export function BookmarksMenu() {
  const [open, setOpen] = useState(false);
  return <><DropdownMenu open={open} onOpenChange={setOpen}><DropdownMenuTrigger asChild><IconButton label={appCopy.browser.bookmarks}><Bookmark size="md" /></IconButton></DropdownMenuTrigger><DropdownMenuContent align="end">
    {open && <BookmarkMenuItems />}
    <DropdownMenuSeparator /><DropdownMenuItem onSelect={() => useButlerStore.getState().setView({ kind: "library" })}>{appCopy.browser.manageBookmarks}</DropdownMenuItem>
  </DropdownMenuContent></DropdownMenu></>;
}
function BookmarkMenuItems() {
  const page = useLibraryPage("bookmark");
  const folders = [...new Set(page.items.map(i => i.folder ?? ""))];
  const entries = (items: LibraryItem[]) => items.map(item => <DropdownMenuItem key={item.id} title={item.title} onSelect={() => void openLibraryItem(item)}><Typo.Label truncate basis="sm">{item.title}</Typo.Label></DropdownMenuItem>);
  return <>{folders.map(folder => folder ? <DropdownMenuSub key={folder}><DropdownMenuSubTrigger><Folder size="sm" />{folder}</DropdownMenuSubTrigger><DropdownMenuSubContent>{entries(page.items.filter(i => i.folder === folder))}</DropdownMenuSubContent></DropdownMenuSub> : entries(page.items.filter(i => !i.folder)))}
    {!page.loading && !page.items.length && <DropdownMenuItem disabled>{page.failed ? appCopy.browser.failed : appCopy.browser.emptyLibrary}</DropdownMenuItem>}
    {page.next_cursor && <DropdownMenuItem onSelect={e => { e.preventDefault(); page.more(); }}>{appCopy.browser.loadMore}</DropdownMenuItem>}
  </>;
}
