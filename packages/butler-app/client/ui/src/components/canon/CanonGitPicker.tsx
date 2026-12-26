import { useEffect, useState } from "react";
import { apiErrorCode } from "@/app/api.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { getCanonGitCandidates, type CanonGitCandidates, type CanonGitKind, type EpicInput } from "@/app/canonApi.ts";
import { notifyError } from "@/app/notifications.ts";
import { FilteredSelectPopover, Popover, PopoverContent, PopoverTrigger, SelectButton } from "@/butler-ds";
import type { CanonGitShownLink } from "./useCanonGit.ts";

const LIMIT = 20;
const commitLabel = (ref: string, title: string | null) => title ? `${ref.slice(0, 7)} ${title}` : ref.slice(0, 7);

/** The repository's branches and commits, read only while the picker is open. */
function useCandidates(projectId: string, open: boolean) {
  const [answer, setAnswer] = useState<CanonGitCandidates | "unavailable" | null>(null);
  useEffect(() => {
    if (!open) return;
    let active = true;
    getCanonGitCandidates(projectId).then(result => { if (active) setAnswer(result); }).catch(error => {
      if (!active) return;
      setAnswer("unavailable");
      if (apiErrorCode(error) !== "git_unavailable") notifyError(error, appCopy.interfaceFeedback.requestFailed);
    });
    return () => { active = false; setAnswer(null); };
  }, [open, projectId]);
  return answer;
}

export function CanonGitPicker({ projectId, links, disabled, onChange }: {
  projectId: string; links: CanonGitShownLink[]; disabled: boolean; onChange: (input: Pick<EpicInput, "branches" | "commits">) => void;
}) {
  useAppLocale();
  const copy = appCopy.canon.git;
  const [open, setOpen] = useState(false), [search, setSearch] = useState("");
  const answer = useCandidates(projectId, open);
  const candidates = answer === "unavailable" ? null : answer;
  const refs = (kind: CanonGitKind) => links.filter(link => link.kind === kind).map(link => link.ref);
  const branches = refs("branch"), commits = refs("commit");
  const toggle = (kind: CanonGitKind, ref: string) => {
    if (disabled) return;
    const current = kind === "branch" ? branches : commits;
    const linked = current.includes(ref);
    if (!linked && current.length >= LIMIT) return;
    const next = linked ? current.filter(item => item !== ref) : [...current, ref];
    onChange(kind === "branch" ? { branches: next } : { commits: next });
  };
  const item = (kind: CanonGitKind, ref: string, label: string) => {
    const current = kind === "branch" ? branches : commits;
    const selected = current.includes(ref);
    return { id: `${kind}:${ref}`, label, selected, onSelect: () => toggle(kind, ref),
      tooltipLabel: !selected && current.length >= LIMIT ? copy.limit : undefined };
  };
  const text = search.trim();
  const query = text.toLocaleLowerCase();
  const matches = (kind: CanonGitKind, ref: string, title: string | null) => kind === "branch"
    ? ref.toLocaleLowerCase().includes(query)
    : ref.toLocaleLowerCase().startsWith(query) || Boolean(title?.toLocaleLowerCase().includes(query));
  const linkedItems = links.filter(link => matches(link.kind, link.ref, link.title))
    .map(link => item(link.kind, link.ref, link.kind === "branch" ? link.ref : commitLabel(link.ref, link.title)));
  const branchItems = (candidates?.branches ?? []).filter(ref => !branches.includes(ref) && matches("branch", ref, null))
    .map(ref => item("branch", ref, ref));
  const commitItems = (candidates?.commits ?? []).filter(commit => !commits.includes(commit.ref) && matches("commit", commit.ref, commit.title))
    .map(commit => item("commit", commit.ref, commitLabel(commit.ref, commit.title)));
  const shownCommits = [...linkedItems.map(shown => shown.id), ...commitItems.map(shown => shown.id)];
  if (/^[0-9a-f]{7,64}$/u.test(query) && !shownCommits.some(id => id.startsWith(`commit:${query}`))) {
    commitItems.push(item("commit", text, copy.commit(text)));
  }
  return <Popover open={open} onOpenChange={open => { setOpen(open); if (!open) setSearch(""); }}>
    <PopoverTrigger asChild><SelectButton size="sm" role="combobox" aria-expanded={open} aria-label={copy.title} disabled={disabled}>
      {copy.link}
    </SelectButton></PopoverTrigger>
    <PopoverContent align="end" data-menu-size="fit" collisionPadding={8}>
      <FilteredSelectPopover title={copy.title} searchLabel={copy.search} searchPlaceholder={copy.searchPlaceholder}
        searchClearLabel={appCopy.canon.clearSearch} searchValue={search} onSearchChange={setSearch}
        filters={[]} activeFilterId="all" onFilterChange={() => undefined}
        groups={[{ id: "linked", title: copy.linked, items: linkedItems }, { id: "branches", title: copy.branches, items: branchItems },
          { id: "commits", title: copy.commits, items: commitItems }]}
        emptyLabel={answer === "unavailable" ? copy.unavailable : answer === null ? appCopy.canon.tags.loading : copy.empty} resultsMaxRows={7} width="fixed" />
    </PopoverContent>
  </Popover>;
}
