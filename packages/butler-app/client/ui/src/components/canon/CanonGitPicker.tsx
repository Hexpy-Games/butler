import { useEffect, useRef, useState } from "react";
import { apiErrorCode } from "@/app/api.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { getCanonGitCandidates, getCanonGitPulls, type CanonGitCandidates, type CanonGitKind, type CanonGitProblem, type CanonGitPulls, type EpicInput } from "@/app/canonApi.ts";
import { notifyError } from "@/app/notifications.ts";
import { useButlerStore } from "@/app/store.ts";
import { FilteredSelectPopover, Popover, PopoverContent, PopoverTrigger, SelectButton, Stack, Switch, Tooltip, Typo, type FilteredSelectItem } from "@/butler-ds";
import { useSettingsUIStore } from "@/stores/settingsUIStore.ts";
import type { CanonGitShownLink } from "./useCanonGit.ts";

const LIMIT = 20;
const INPUT_KEYS = { branch: "branches", commit: "commits", pr: "prs" } as const;
const PULL_ADDRESS = /^https?:\/\/(?:www\.)?github\.com\/([^/\s]+\/[^/\s]+)\/pull\/(\d+)(?:[/?#]\S*)?$/iu;
const commitLabel = (ref: string, title: string | null) => title ? `${ref.slice(0, 7)} ${title}` : ref.slice(0, 7);
const pullLabel = (ref: string, title: string | null) => title ? `#${ref} ${title}` : `#${ref}`;
/** How a link is written back: a PR names its repository. */
const linkValue = (link: { kind: CanonGitKind; repo: string; ref: string }) => link.kind === "pr" ? `${link.repo}#${link.ref}` : link.ref;

/** A typed PR address or `#n`. */
function typedPull(text: string): { number: string; repo?: string } | null {
  const address = text.match(PULL_ADDRESS);
  if (address) return { repo: address[1]!, number: address[2]! };
  const number = text.match(/^#(\d+)$/u);
  return number ? { number: number[1]! } : null;
}

/** Whether a known PR is what the search asks for. */
function pullMatches(pull: { repo: string; ref: string; title: string | null }, text: string) {
  const typed = typedPull(text);
  if (!typed) return pullLabel(pull.ref, pull.title).toLocaleLowerCase().includes(text.toLocaleLowerCase());
  return pull.ref === typed.number && (!typed.repo || pull.repo.toLowerCase() === `github.com/${typed.repo}`.toLowerCase());
}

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

/** The repository's open PRs on GitHub, read apart from the local candidates so they never hold those back. */
function usePulls(projectId: string, wanted: boolean) {
  const [answer, setAnswer] = useState<CanonGitPulls | null>(null);
  useEffect(() => {
    if (!wanted) return;
    let active = true;
    // The group is optional: without an answer it stays empty.
    getCanonGitPulls(projectId).then(result => { if (active) setAnswer(result); }).catch(() => undefined);
    return () => { active = false; setAnswer(null); };
  }, [wanted, projectId]);
  return answer;
}

function saveGithubStatus(github_status_enabled: boolean) {
  const { settings, setSettings } = useButlerStore.getState();
  if (!useSettingsUIStore.getState().draft) useSettingsUIStore.setState({ draft: settings, baseline: settings });
  void useSettingsUIStore.getState().update({ github_status_enabled }, setSettings, { silent: true });
}

function GithubStatusRow({ enabled, problem }: { enabled: boolean; problem: CanonGitProblem | null | undefined }) {
  const copy = appCopy.canon.git;
  return <Stack align="row" justify="between" cross="center" gap="sm">
    <Stack inline align="row" cross="center" gap="sm" minWidth="0">
      {copy.githubStatus}
      {enabled && problem && <Tooltip wrap label={copy.problemDetails[problem]}>
        <Typo.Caption as="span" tone="warning">{copy.problems[problem]}</Typo.Caption>
      </Tooltip>}
    </Stack>
    <Switch size="sm" aria-label={copy.githubStatus} checked={enabled} onCheckedChange={saveGithubStatus} />
  </Stack>;
}

export function CanonGitPicker({ projectId, links, problem, disabled, onChange }: {
  projectId: string; links: CanonGitShownLink[]; problem: CanonGitProblem | null | undefined; disabled: boolean;
  onChange: (input: Pick<EpicInput, "branches" | "commits" | "prs">) => void;
}) {
  useAppLocale();
  const copy = appCopy.canon.git;
  const [open, setOpen] = useState(false), [search, setSearch] = useState("");
  const trigger = useRef<HTMLButtonElement>(null);
  const answer = useCandidates(projectId, open);
  const githubStatus = useButlerStore(state => state.settings.github_status_enabled);
  const pulls = usePulls(projectId, open && githubStatus);
  const candidates = answer === "unavailable" ? null : answer;
  const refs = (kind: CanonGitKind) => links.filter(link => link.kind === kind).map(linkValue);
  const branches = refs("branch"), commits = refs("commit"), prs = refs("pr");
  const values = { branch: branches, commit: commits, pr: prs };
  const toggle = (kind: CanonGitKind, ref: string) => {
    if (disabled) return;
    const current = values[kind];
    const linked = current.includes(ref);
    if (!linked && current.length >= LIMIT) return;
    const next = linked ? current.filter(item => item !== ref) : [...current, ref];
    onChange({ [INPUT_KEYS[kind]]: next });
  };
  const item = (kind: CanonGitKind, ref: string, label: string): FilteredSelectItem => {
    const current = values[kind];
    const selected = current.includes(ref);
    return { id: `${kind}:${ref}`, label, selected, onSelect: () => toggle(kind, ref),
      tooltipLabel: !selected && current.length >= LIMIT ? copy.limit : undefined };
  };
  const text = search.trim();
  const query = text.toLocaleLowerCase();
  const matches = (kind: CanonGitKind, ref: string, title: string | null) => kind === "branch"
    ? ref.toLocaleLowerCase().includes(query)
    : ref.toLocaleLowerCase().startsWith(query) || Boolean(title?.toLocaleLowerCase().includes(query));
  const linkedItems = links.filter(link => link.kind === "pr" ? pullMatches(link, text) : matches(link.kind, link.ref, link.title))
    .map(link => item(link.kind, linkValue(link),
      link.kind === "branch" ? link.ref : link.kind === "pr" ? pullLabel(link.ref, link.title) : commitLabel(link.ref, link.title)));
  const openPulls = githubStatus ? pulls?.pulls ?? [] : [];
  const pullItems = openPulls.filter(pull => !prs.includes(`${pull.repo}#${pull.ref}`) && pullMatches(pull, text))
    .map(pull => item("pr", `${pull.repo}#${pull.ref}`, pullLabel(pull.ref, pull.title)));
  const typed = typedPull(text);
  // `#n` is a PR of origin: only origin's candidates, or a linked PR of the repository an address names, stand for it.
  if (typed && !openPulls.some(pull => pullMatches(pull, text))
    && !(typed.repo && links.some(link => link.kind === "pr" && pullMatches(link, text)))) {
    const offer = item("pr", text, typed.repo ? `PR #${typed.number} ${typed.repo}` : `PR #${typed.number}`);
    pullItems.push(githubStatus ? offer : { ...offer, onSelect: undefined, tooltipLabel: copy.off });
  }
  const branchItems = (candidates?.branches ?? []).filter(ref => !branches.includes(ref) && matches("branch", ref, null))
    .map(ref => item("branch", ref, ref));
  const commitItems = (candidates?.commits ?? []).filter(commit => !commits.includes(commit.ref) && matches("commit", commit.ref, commit.title))
    .map(commit => item("commit", commit.ref, commitLabel(commit.ref, commit.title)));
  const shownCommits = [...linkedItems.map(shown => shown.id), ...commitItems.map(shown => shown.id)];
  if (/^[0-9a-f]{7,64}$/u.test(query) && !shownCommits.some(id => id.startsWith(`commit:${query}`))) {
    commitItems.push(item("commit", text, copy.commit(text)));
  }
  return <Popover open={open} onOpenChange={open => { setOpen(open); if (!open) setSearch(""); }}>
    <PopoverTrigger asChild><SelectButton ref={trigger} size="sm" role="combobox" aria-expanded={open} aria-label={copy.title} disabled={disabled}>
      {copy.link}
    </SelectButton></PopoverTrigger>
    {/* Focus moves in, or Tab would leave the popover and close it before its controls. */}
    <PopoverContent align="end" data-menu-size="fit" collisionPadding={8}
      onOpenAutoFocus={event => { event.preventDefault(); (event.currentTarget as HTMLElement).querySelector("input")?.focus(); }}
      onEscapeKeyDown={() => trigger.current?.focus()}>
      <FilteredSelectPopover title={copy.title} searchLabel={copy.search} searchPlaceholder={copy.searchPlaceholder}
        searchClearLabel={appCopy.canon.clearSearch} searchValue={search} onSearchChange={setSearch}
        filters={[]} activeFilterId="all" onFilterChange={() => undefined}
        footerTitle={<GithubStatusRow enabled={githubStatus} problem={problem ?? pulls?.problem} />}
        groups={[{ id: "linked", title: copy.linked, items: linkedItems }, { id: "pulls", title: copy.pulls, items: pullItems }, { id: "branches", title: copy.branches, items: branchItems },
          { id: "commits", title: copy.commits, items: commitItems }]}
        emptyLabel={answer === "unavailable" ? copy.unavailable : answer === null ? appCopy.canon.tags.loading : copy.empty} resultsMaxRows={7} width="fixed" />
    </PopoverContent>
  </Popover>;
}
