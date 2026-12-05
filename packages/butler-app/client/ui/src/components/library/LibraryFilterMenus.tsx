import { appCopy } from "@/app/copy";
import type { LibraryKind } from "@/app/types";
import {
  Box, ButtonContainer, ChevronsUpDown, DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuItem, DropdownMenuRadioGroup,
  DropdownMenuRadioItem, DropdownMenuSeparator, DropdownMenuTrigger, SelectButton, SlidersHorizontal,
} from "@/butler-ds";
import { useLibraryFacets, useLibraryTags, type DatePreset, type LibrarySort } from "./libraryApi";
import { setFilters, useLibraryFilters } from "./libraryFilters";
import { useLibraryDialogs } from "./libraryDialogs";
import { DateRangeFields } from "./DateRangeFields";

const DATES: DatePreset[] = ["today", "week", "month", "year"];
const SORTS: LibrarySort[] = ["new", "old", "name", "site"];

/** Tags (all must match), site, date and sort; each trigger shows how many values are chosen. */
export function LibraryFilterMenus({ kind, group }: { kind?: LibraryKind; group?: string }) {
  const copy = appCopy.library;
  const filters = useLibraryFilters();
  const isArtifact = kind === "artifact";
  const facets = useLibraryFacets(kind ?? "scrap", group, true, isArtifact ? { type: filters.type, session: filters.session?.id } : undefined);
  const artifacts = useLibraryFacets("artifact", undefined, !kind);
  const bookmarks = useLibraryFacets("bookmark", undefined, !kind);
  const sites = kind ? facets.sites : [...new Set([facets, artifacts, bookmarks].flatMap((f) => f.sites.map((s) => s.site)))].sort().map((site) => ({ site, count: [facets, artifacts, bookmarks].flatMap((f) => f.sites).filter((s) => s.site === site).reduce((n, s) => n + s.count, 0) }));
  const all = useLibraryTags();
  const tags = kind ? facets.tags : all.tags;
  const toggle = (name: string, on: boolean) => setFilters({ tags: on ? [...filters.tags, name] : filters.tags.filter((t) => t !== name) });
  return (
    <ButtonContainer size="sm" data-test-class="library-filters">
      {isArtifact ? <>
        <ArtifactFilterMenu filter="type" value={filters.type}
          options={facets.types?.map(({ type, count }) => ({ id: type, name: copy.types[type], count })) ?? []}
          onChange={(id) => setFilters({ type: facets.types?.find(({ type }) => type === id)?.type })} />
        <ArtifactFilterMenu filter="session" value={filters.session?.id}
          options={facets.sessions?.map(({ id, title, count }) => ({ id, name: title, count })) ?? []}
          onChange={(id) => {
            const session = facets.sessions?.find((session) => session.id === id);
            setFilters({ session: session ? { id: session.id, title: session.title } : undefined });
          }} />
      </> : null}
      <DropdownMenu>
        <Box shrink={false} basis="content"><DropdownMenuTrigger asChild><SelectButton size="sm" count={filters.tags.length} data-filter="tags">{copy.tags}</SelectButton></DropdownMenuTrigger></Box>
        <DropdownMenuContent align="end">
          {tags.map((tag) => (
            <DropdownMenuCheckboxItem key={tag.name} checked={filters.tags.includes(tag.name)} onSelect={(event) => event.preventDefault()}
              onCheckedChange={(on) => toggle(tag.name, on === true)}>{`${tag.name} · ${tag.count}`}</DropdownMenuCheckboxItem>
          ))}
          {tags.length ? <DropdownMenuSeparator /> : null}
          <DropdownMenuItem onSelect={() => useLibraryDialogs.setState({ tags: true })}><SlidersHorizontal size="sm" />{copy.manageTags}</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      {sites.length ? (
        <DropdownMenu>
          <Box shrink={false} basis="content"><DropdownMenuTrigger asChild><SelectButton size="sm" count={filters.site ? 1 : 0} data-filter="site">{copy.sites}</SelectButton></DropdownMenuTrigger></Box>
          <DropdownMenuContent align="end">
            <DropdownMenuRadioGroup value={filters.site ?? ""} onValueChange={(site) => setFilters({ site: site || undefined })}>
              <DropdownMenuRadioItem value="">{copy.kinds.all}</DropdownMenuRadioItem>
              {sites.map((site) => <DropdownMenuRadioItem key={site.site} value={site.site}>{`${site.site} · ${site.count}`}</DropdownMenuRadioItem>)}
            </DropdownMenuRadioGroup>
          </DropdownMenuContent>
        </DropdownMenu>
      ) : null}
      <DropdownMenu>
        <Box shrink={false} basis="content"><DropdownMenuTrigger asChild><SelectButton size="sm" count={filters.date || filters.since || filters.until ? 1 : 0} data-filter="date">{copy.date}</SelectButton></DropdownMenuTrigger></Box>
        <DropdownMenuContent align="end">
          <DropdownMenuRadioGroup value={filters.date ?? ""} onValueChange={(date) => setFilters({ date: (date || undefined) as DatePreset | undefined, since: undefined, until: undefined })}>
            <DropdownMenuRadioItem value="">{copy.anyDate}</DropdownMenuRadioItem>
            {DATES.map((date) => <DropdownMenuRadioItem key={date} value={date}>{copy.dates[date]}</DropdownMenuRadioItem>)}
          </DropdownMenuRadioGroup>
          <DropdownMenuSeparator />
          <DateRangeFields />
        </DropdownMenuContent>
      </DropdownMenu>
      <DropdownMenu>
        <Box shrink={false} basis="content"><DropdownMenuTrigger asChild><SelectButton size="sm" data-filter="sort" aria-label={copy.sort}><ChevronsUpDown size="sm" />{copy.sorts[filters.sort]}</SelectButton></DropdownMenuTrigger></Box>
        <DropdownMenuContent align="end">
          <DropdownMenuRadioGroup value={filters.sort} onValueChange={(sort) => setFilters({ sort: sort as LibrarySort })}>
            {SORTS.map((sort) => <DropdownMenuRadioItem key={sort} value={sort}>{copy.sorts[sort]}</DropdownMenuRadioItem>)}
          </DropdownMenuRadioGroup>
        </DropdownMenuContent>
      </DropdownMenu>
    </ButtonContainer>
  );
}

function ArtifactFilterMenu({ filter, value, options, onChange }: {
  filter: "type" | "session";
  value?: string;
  options: { id: string; name: string; count: number }[];
  onChange: (id: string) => void;
}) {
  const copy = appCopy.library;
  return <DropdownMenu>
    <Box shrink={false} basis="content"><DropdownMenuTrigger asChild><SelectButton size="sm" count={value ? 1 : 0} data-filter={filter}>{copy[filter]}</SelectButton></DropdownMenuTrigger></Box>
    <DropdownMenuContent align="end">
      <DropdownMenuRadioGroup value={value ?? ""} onValueChange={onChange}>
        <DropdownMenuRadioItem value="">{copy.kinds.all}</DropdownMenuRadioItem>
        {options.map(({ id, name, count }) => <DropdownMenuRadioItem key={id} value={id}>{`${name} · ${count}`}</DropdownMenuRadioItem>)}
      </DropdownMenuRadioGroup>
    </DropdownMenuContent>
  </DropdownMenu>;
}
