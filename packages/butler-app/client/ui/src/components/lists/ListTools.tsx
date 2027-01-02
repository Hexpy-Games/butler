import type { ReactNode } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { useLists, type InsideFilter, type ListFilter } from "@/app/lists";
import { useOrganization } from "@/app/space/organization";
import { useButlerStore } from "@/app/store";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuRadioGroup, DropdownMenuRadioItem,
  DropdownMenuSeparator, DropdownMenuTrigger, IconButton, ListFilter as FilterIcon, MoreHorizontal, Search } from "@/butler-ds";

const FILTERS: ListFilter[] = ["all", "running", "attention", "pinned"];
const INSIDE: InsideFilter[] = ["open", "done", "all", "attention", "pinned"];

/** Filter, search and the rest, the same in every list; `children` is the list's own way to add. `inside`: a project's contents. `sorts`: rows can stand by time or by group. */
export function ListTools({ inside = false, sorts = false, children }: { inside?: boolean; sorts?: boolean; children?: ReactNode }) {
  useAppLocale();
  const copy = appCopy.lists;
  const lists = useLists();
  const filters = inside ? INSIDE : FILTERS, filter = inside ? lists.inside : lists.filter;
  return <>
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton label={copy.filter} selected={filter !== filters[0]} data-test-class="list-filter"><FilterIcon size="md" /></IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" sideOffset={6}>
        <DropdownMenuRadioGroup value={filter} onValueChange={value => useLists.setState(inside ? { inside: value as InsideFilter } : { filter: value as ListFilter })}>
          {filters.map(key => <DropdownMenuRadioItem key={key} value={key}>{copy[key]}</DropdownMenuRadioItem>)}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
    <IconButton label={appCopy.space.search} onClick={() => useButlerStore.getState().setCommandOpen(true)}><Search size="md" /></IconButton>
    <ListMore sorts={sorts} />
    {children}
  </>;
}

function ListMore({ sorts }: { sorts: boolean }) {
  const copy = appCopy.lists;
  const grouped = useLists(s => s.grouped);
  const archived = useButlerStore(s => s.navigation.archive_count ?? 0);
  return <DropdownMenu>
    <DropdownMenuTrigger asChild><IconButton label={copy.more} data-test-class="list-more"><MoreHorizontal size="md" /></IconButton></DropdownMenuTrigger>
    <DropdownMenuContent align="end" sideOffset={6}>
      {sorts && <>
        <DropdownMenuLabel>{copy.sort}</DropdownMenuLabel>
        <DropdownMenuRadioGroup value={grouped ? "group" : "recent"} onValueChange={value => useLists.setState({ grouped: value === "group" })}>
          <DropdownMenuRadioItem value="recent">{copy.byRecent}</DropdownMenuRadioItem>
          <DropdownMenuRadioItem value="group">{copy.byGroup}</DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem inset onSelect={() => {
          useLists.setState({ grouped: true });
          useOrganization.getState().setDialog({ kind: "create", parentKey: null });
        }}>{appCopy.space.newGroup}</DropdownMenuItem>
      </>}
      <DropdownMenuItem inset={sorts} onSelect={() => useButlerStore.getState().openSettings("archive")}>
        {archived ? appCopy.clearChat.archiveCount(archived) : appCopy.space.archives}
      </DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>;
}
