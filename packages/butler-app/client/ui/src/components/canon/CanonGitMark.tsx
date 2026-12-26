import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { EpicCard } from "@/app/canonApi.ts";
import { GitBranch, GitMerge, GitPullRequest, GitPullRequestClosed, GitPullRequestDraft, IconSlot, Stack, Tooltip } from "@/butler-ds";
import { useCanonGitLinks, type CanonGitShownLink } from "./useCanonGit.ts";

/** The mark takes the first of these that any link has. */
const PRECEDENCE = ["open", "draft", "working", "closed", "missing", "no_access", "unknown", "merged"] as const;

export function CanonGitIcon({ link, size }: { link: Pick<CanonGitShownLink, "kind" | "state">; size: "xs" | "sm" }) {
  if (link.state === "open") return <GitPullRequest size={size} />;
  if (link.state === "draft") return <GitPullRequestDraft size={size} />;
  if (link.state === "closed") return <GitPullRequestClosed size={size} />;
  if (link.state === "merged") return <GitMerge size={size} />;
  return link.kind === "pr" ? <GitPullRequest size={size} /> : <GitBranch size={size} />;
}

/** The card's one mark for all linked branches and PRs; the most open state picks its look. */
export function CanonGitMark({ epic }: { epic: EpicCard }) {
  useAppLocale();
  const copy = appCopy.canon.git;
  const { links } = useCanonGitLinks({ id: epic.id, project_id: epic.project_id, git: epic.git?.filter(link => link.kind !== "commit") });
  if (!links.length) return null;
  const states = links.map(link => link.state ?? "unknown");
  const state = PRECEDENCE.find(candidate => states.includes(candidate))!;
  const { kind } = links[states.indexOf(state)]!;
  const label = links.map(link => {
    const name = link.kind === "pr" ? `#${link.ref}` : link.ref;
    return link.state ? `${name} ${copy.states[link.state]}` : name;
  }).join(" · ");
  const active = state === "open" || state === "draft" || state === "working" || state === "merged";
  return <Stack shrink={false}>
    <Tooltip wrap label={label}>
      <IconSlot size="xs" tone={active ? "secondary" : "tertiary"} role="img" aria-label={label}
        data-test-class="canon-git-mark" data-state={state}>
        <CanonGitIcon link={{ kind, state }} size="sm" />
      </IconSlot>
    </Tooltip>
  </Stack>;
}
