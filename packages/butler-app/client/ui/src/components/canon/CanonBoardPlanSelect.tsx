import { useState } from "react";
import { appCopy } from "@/app/copy.ts";
import type { PlanCards } from "@/app/canonApi.ts";
import { FilteredSelectPopover, Popover, PopoverContent, PopoverTrigger, SelectButton } from "@/butler-ds";
import { finishedPlan } from "./canonLanes.ts";
// Finished plans shown before "more".
const FINISHED_SHOWN = 5;
export function CanonBoardPlanSelect({ plans, value, onChange, bottomInset = 0 }: {
  bottomInset?: number; plans: PlanCards[]; value: string | null; onChange: (id: string | null) => void;
}) {
  const [open, setOpen] = useState(false), [search, setSearch] = useState(""), [expanded, setExpanded] = useState(false);
  const copy = appCopy.canon;
  const change = (open: boolean) => { setOpen(open); if (!open) { setSearch(""); setExpanded(false); } };
  const found = (plan: { title: string }) => plan.title.toLocaleLowerCase().includes(search.toLocaleLowerCase());
  const item = (plan: { id: string | null; title: string }) => ({
    id: plan.id ?? "backlog", label: plan.title, selected: plan.id === value,
    onSelect: () => { onChange(plan.id); change(false); },
  });
  const active = [...plans.filter(plan => !finishedPlan(plan)), { id: null, title: copy.backlog }].filter(found);
  const finished = plans.filter(plan => finishedPlan(plan) && found(plan)).sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0));
  const foldable = !search && finished.length > FINISHED_SHOWN && !finished.slice(FINISHED_SHOWN).some(plan => plan.id === value);
  const shown = foldable && !expanded ? finished.slice(0, FINISHED_SHOWN) : finished;
  // The same row folds and unfolds, so keyboard focus stays on it.
  const fold = foldable ? [{ id: "more", label: expanded ? copy.planGroups.less : copy.planGroups.more, onSelect: () => setExpanded(!expanded) }] : [];
  return <Popover open={open} onOpenChange={change}>
    <PopoverTrigger asChild><SelectButton size="sm" aria-label={copy.plan}>
      {plans.find(plan => plan.id === value)?.title ?? copy.backlog}
    </SelectButton></PopoverTrigger>
    <PopoverContent align="start" data-menu-size="fit" collisionPadding={{ top: 56, right: 8, left: 8, bottom: bottomInset + 8 }}>
      <FilteredSelectPopover title={copy.plan} searchLabel={copy.searchPlan} searchPlaceholder={copy.searchPlan}
        searchClearLabel={copy.clearSearch} searchValue={search} onSearchChange={setSearch}
        filters={[]} activeFilterId="" onFilterChange={() => undefined} emptyLabel={copy.noResults} width="fixed"
        groups={[{ id: "active", title: copy.planGroups.active, items: active.map(item) },
          { id: "finished", title: copy.planGroups.finished, items: [...shown.map(item), ...fold] }]} />
    </PopoverContent>
  </Popover>;
}
