import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { EpicCard } from "@/app/canonApi.ts";
import { GitBranch, GitMerge, IconSlot, Stack, Tooltip } from "@/butler-ds";
import { useCanonGitLinks } from "./useCanonGit.ts";

/** The card's one mark for all linked branches; the most open state picks its look. */
export function CanonGitMark({ epic }: { epic: EpicCard }) {
  useAppLocale();
  const copy = appCopy.canon.git;
  const links = useCanonGitLinks({ id: epic.id, project_id: epic.project_id, git: epic.git?.filter(link => link.kind === "branch") });
  if (!links.length) return null;
  const state = links.some(link => link.state === "working") ? "working"
    : links.some(link => link.state === "missing") ? "missing"
    : links.every(link => link.state === "merged") ? "merged" : "unknown";
  const label = links.map(link => link.state ? `${link.ref} ${copy.states[link.state]}` : link.ref).join(" · ");
  return <Stack shrink={false}>
    <Tooltip wrap label={label}>
      <IconSlot size="xs" tone={state === "working" || state === "merged" ? "secondary" : "tertiary"} role="img" aria-label={label}
        data-test-class="canon-git-mark" data-state={state}>
        {state === "merged" ? <GitMerge size="sm" /> : <GitBranch size="sm" />}
      </IconSlot>
    </Tooltip>
  </Stack>;
}
