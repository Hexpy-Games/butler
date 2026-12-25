import { useMemo, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { CanonOverview } from "@/app/canonApi.ts";
import { FilteredSelectPopover, IconButton, Popover, PopoverContent, PopoverTrigger, Search, Stack, Typo } from "@/butler-ds";
import { CanonStatusGlyph } from "./CanonStatusGlyph.tsx";
const searchText = (text: string) => text.normalize("NFC").toLocaleLowerCase();
/** Rough text width: Hangul, kana and Han characters are about twice as wide as Latin ones. */
const textUnits = (text: string) => text.replace(/[\u1100-\uffff]/gu, "xx").length;
/** Title, then plan, on one line: when both do not fit, the narrower text keeps its width up to its cap and the wider one is cut. */
function TaskLabel({ title, plan }: { title: string; plan: string }) {
  const keepPlan = textUnits(plan) < textUnits(title);
  return <Stack as="span" align="row" cross="center" gap="xs">
    <Typo.Text truncate shrink={keepPlan} maxWidth={keepPlan ? undefined : "3/5"}>{title}</Typo.Text>
    <Typo.Caption tone="secondary" truncate shrink={!keepPlan} maxWidth={keepPlan ? "1/2" : undefined}>{plan}</Typo.Caption>
  </Stack>;
}
/** Finds a task anywhere in the project; the board already holds every title and description. */
export function CanonBoardSearch({ canon, bottomInset = 0, onSelect }: { canon: CanonOverview | null; bottomInset?: number; onSelect: (id: string) => void }) {
  useAppLocale();
  const copy = appCopy.canon;
  const [open, setOpen] = useState(false), [search, setSearch] = useState("");
  const change = (open: boolean) => { setOpen(open); if (!open) setSearch(""); };
  const trigger = useRef<HTMLButtonElement>(null), form = useRef<HTMLFormElement>(null);
  const tasks = useMemo(() => open && canon ? [...canon.plans, { title: null, works: canon.backlog }].flatMap(plan => plan.works.map(epic =>
    ({ epic, plan: plan.title, title: searchText(epic.title), description: searchText(epic.description) }))) : [], [open, canon]);
  const terms = searchText(search).split(/\s+/u).filter(Boolean);
  const inTitle = (task: (typeof tasks)[number]) => terms.every(term => task.title.includes(term));
  const byTitle = tasks.filter(inTitle);
  const byText = tasks.filter(task => !inTitle(task) && terms.every(term => task.title.includes(term) || task.description.includes(term)));
  const choose = (id: string) => { trigger.current?.focus(); change(false); onSelect(id); };
  const item = ({ epic, plan }: (typeof tasks)[number]) => ({
    id: epic.id, icon: <CanonStatusGlyph status={epic.canon_status} />, label: <TaskLabel title={epic.title} plan={plan ?? copy.backlog} />,
    onSelect: () => choose(epic.id),
  });
  return <Popover open={open} onOpenChange={change}>
    <PopoverTrigger asChild><IconButton ref={trigger} label={copy.searchEpic} disabled={!canon}><Search size="sm" /></IconButton></PopoverTrigger>
    <PopoverContent align="start" data-menu-size="fit" collisionPadding={{ top: 56, right: 8, left: 8, bottom: bottomInset + 8 }}
      onOpenAutoFocus={event => { event.preventDefault(); form.current?.querySelector("input")?.focus(); }}
      onEscapeKeyDown={() => trigger.current?.focus()}>
      {/* Enter that ends a composition is the IME's, as in the composer. */}
      <form ref={form} onSubmit={event => { event.preventDefault(); const first = byTitle[0] ?? byText[0]; if (terms.length && first) choose(first.epic.id); }}
        onKeyDown={event => { if (event.key === "Enter" && (event.nativeEvent.isComposing || event.keyCode === 229)) event.preventDefault(); }}>
        <FilteredSelectPopover title={copy.searchEpic} searchLabel={copy.searchEpic} searchPlaceholder={copy.searchEpic}
          searchClearLabel={copy.clearSearch} searchValue={search} onSearchChange={setSearch}
          filters={[]} activeFilterId="" onFilterChange={() => undefined} emptyLabel={copy.noResults} width="fixed"
          groups={[{ id: "title", title: terms.length ? copy.title : undefined, items: byTitle.map(item) },
            { id: "description", title: copy.description, items: byText.map(item) }]} />
      </form>
    </PopoverContent>
  </Popover>;
}
