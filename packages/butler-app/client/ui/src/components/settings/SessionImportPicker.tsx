import { useMemo, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { Button, ButtonContainer, CheckCard, CheckCardList, DisclosureRow, EmptyLine, Input, ScrollArea, SegmentedControl, Spinner, Stack, Typo } from "@/butler-ds";
import { AgentImportItems } from "../imports/AgentImportItems";
import { allItems, countItems } from "../imports/agentItems";
import type { useToolImport } from "../imports/useToolImport";
import type { AgentImportSource } from "./agentImportApi";
import type { SessionImportDays, SessionImportList, SourceConversation } from "./sessionImportApi";

const ranges = [30, 90, 0] as const;

export function SessionImportSelection({ source, tool, search, onSearch }: {
  source: AgentImportSource; tool: ReturnType<typeof useToolImport>; search: string; onSearch: (search: string) => void;
}) {
  const copy = appCopy.settings.agentImport.sessions;
  const flow = tool.sessions;
  return <>
    {(source.instructions_file || source.instructions || source.servers > 0) && <SessionImportSettings source={source} tool={tool} />}
    <Typo.SectionTitle>{copy.conversations}</Typo.SectionTitle>
    <SegmentedControl ariaLabel={copy.period} value={String(flow.days)} options={ranges.map(days => ({
      value: String(days), label: days ? copy.days(days) : copy.all,
    }))} onValueChange={value => flow.changeDays(Number(value) as SessionImportDays)} />
    <Input type="search" value={search} aria-label={copy.search} placeholder={copy.search}
      onChange={event => onSearch(event.target.value)} />
    {flow.list ? <SessionImportPicker list={flow.list} search={search} picks={flow.picks} onPick={flow.pick} />
      : !flow.retryList && <Stack align="row" justify="center" role="status" aria-label={copy.conversations}><Spinner /></Stack>}
  </>;
}

function SessionImportSettings({ source, tool }: { source: AgentImportSource; tool: ReturnType<typeof useToolImport> }) {
  const copy = appCopy.settings.agentImport.sessions;
  const [open, setOpen] = useState(true);
  const all = allItems(source);
  const selectable = countItems(source, all);
  const choice = tool.choice;
  const allPicked = tool.settingsCount === selectable;
  return <DisclosureRow title={copy.settings} count={Number(Boolean(source.instructions_file || source.instructions)) + source.servers}
    meta={tool.settingsCount > 0 ? copy.picked(tool.settingsCount) : undefined} open={open} onToggle={() => setOpen(!open)}>
    {open && <Stack gap="sm" cross="stretch">
      <ButtonContainer size="sm">
        <Button size="sm" variant="outline" disabled={!selectable || tool.sessions.busy}
          onClick={() => tool.setChoice(allPicked ? { instructions: false, servers: [] } : all)}>
          {allPicked && selectable ? copy.deselect : copy.selectAll}
        </Button>
      </ButtonContainer>
      <AgentImportItems source={source} choice={choice} busy={tool.sessions.busy} label={copy.settings}
        onInstructions={() => tool.setChoice({ ...choice, instructions: !choice.instructions })}
        onServer={name => tool.setChoice({ ...choice, servers: choice.servers.includes(name)
          ? choice.servers.filter(server => server !== name) : [...choice.servers, name] })} />
    </Stack>}
  </DisclosureRow>;
}

interface PickerProps {
  list: SessionImportList;
  search: string;
  picks: Set<string>;
  onPick: (ids: string[], checked: boolean) => void;
}

export function SessionImportPicker({ list, search, picks, onPick }: PickerProps) {
  const copy = appCopy.settings.agentImport.sessions;
  const query = search.trim().toLowerCase();
  const folders = useMemo(() => {
    const groups = new Map<string | null, SourceConversation[]>();
    const sorted = [...list.conversations].sort((a, b) =>
      (Date.parse(b.last_at ?? "") || 0) - (Date.parse(a.last_at ?? "") || 0));
    for (const item of sorted) {
      if (!(item.title ?? "").toLowerCase().includes(query) && !(item.cwd ?? "").toLowerCase().includes(query)) continue;
      const group = groups.get(item.cwd);
      if (group) group.push(item);
      else groups.set(item.cwd, [item]);
    }
    const withoutFolder = groups.get(null);
    groups.delete(null);
    if (withoutFolder) groups.set(null, withoutFolder);
    return groups;
  }, [list, query]);

  if (!folders.size) return <EmptyLine message={list.conversations.length ? copy.noMatches : copy.empty} />;
  return <Stack gap="xs">
    {[...folders].map(([path, items]) => <SessionImportFolder key={path ?? ""} path={path} items={items}
      initialOpen={folders.size === 1} search={query} picks={picks} onPick={onPick} />)}
  </Stack>;
}

function SessionImportFolder({ path, items, initialOpen, search, picks, onPick }: {
  path: string | null; items: SourceConversation[]; initialOpen: boolean; search: string;
  picks: Set<string>; onPick: PickerProps["onPick"];
}) {
  const locale = useAppLocale();
  const copy = appCopy.settings.agentImport.sessions;
  const [expanded, setExpanded] = useState<boolean>();
  const [searchExpansion, setSearchExpansion] = useState<{ query: string; open: boolean }>();
  const [limit, setLimit] = useState(50);
  const open = search ? searchExpansion?.query !== search || searchExpansion.open : expanded ?? initialOpen;
  const title = path ? path.split(/[/\\]/).filter(Boolean).at(-1) ?? path : copy.noFolder;
  const ids = items.filter(item => !item.imported).map(item => item.id);
  const picked = ids.filter(id => picks.has(id)).length;
  const allPicked = picked === ids.length;
  const dates = new Intl.DateTimeFormat(locale, { dateStyle: "medium" });

  return <DisclosureRow title={title} description={path ? <Typo.Text wrap="anywhere">{path}</Typo.Text> : undefined} count={items.length}
    meta={picked > 0 ? copy.picked(picked) : undefined} open={open} onToggle={() => {
      if (search) setSearchExpansion({ query: search, open: !open });
      else setExpanded(!open);
    }}>
    {open && <Stack gap="sm" cross="stretch">
      <ButtonContainer size="sm">
        <Button size="sm" variant="outline" disabled={!ids.length}
          onClick={() => onPick(ids, !allPicked)}>{allPicked && ids.length ? copy.deselect : copy.selectAll}</Button>
      </ButtonContainer>
      <CheckCardList label={title}>
        {items.slice(0, limit).map(item => {
          const lastAt = Date.parse(item.last_at ?? "");
          const description = [Number.isFinite(lastAt) ? dates.format(lastAt) : null, item.imported ? copy.alreadyImported : null].filter(Boolean).join(" · ");
          return <CheckCard key={item.id} title={item.title || copy.untitled} description={description}
            checked={!item.imported && picks.has(item.id)} disabled={item.imported}
            disabledReason={item.imported ? copy.alreadyImported : undefined}
            onCheckedChange={checked => onPick([item.id], checked)} />;
        })}
      </CheckCardList>
      {items.length > limit && <ButtonContainer size="sm">
        <Button size="sm" variant="ghost" onClick={() => setLimit(limit + 50)}>{copy.more}</Button>
      </ButtonContainer>}
    </Stack>}
  </DisclosureRow>;
}

export function SessionImportNewProjects({ paths }: { paths: string[] }) {
  const copy = appCopy.settings.agentImport.sessions;
  const [open, setOpen] = useState(false);
  if (!paths.length) return null;
  return <DisclosureRow title={copy.newProjects(paths.length)} description={copy.newProjectsDescription}
    open={open} onToggle={() => setOpen(!open)}>
    <ScrollArea maxHeight="xs"><Stack gap="xs">
      {paths.map(path => <Typo.Caption wrap="anywhere" key={path}>{path}</Typo.Caption>)}
    </Stack></ScrollArea>
  </DisclosureRow>;
}
