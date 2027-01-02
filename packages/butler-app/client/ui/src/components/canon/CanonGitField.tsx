import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { CanonGitProblem, EpicDetail, EpicInput } from "@/app/canonApi.ts";
import { useCanonOnlineLink } from "@/app/canonOnline.ts";
import { Box, KeyValueRow, Stack, Tag, Tooltip } from "@/butler-ds";
import { CanonGitIcon } from "./CanonGitMark.tsx";
import { CanonGitPicker } from "./CanonGitPicker.tsx";
import { useCanonGitLinks, type CanonGitShownLink } from "./useCanonGit.ts";

/** A Tag never wraps or truncates, so a long branch name is cut in its middle. */
const shortName = (name: string) => name.length > 32 ? `${name.slice(0, 16)}…${name.slice(-15)}` : name;

const KIND_ORDER = { pr: 0, branch: 1, commit: 2 } as const;
const TONES = { open: "accent", merged: "success", missing: "warning", no_access: "warning" } as const;

export function CanonGitField({ epic, disabled, locked, onWrite }: {
  epic: EpicDetail; disabled: boolean; locked?: string; onWrite: (input: EpicInput) => Promise<boolean>;
}) {
  useAppLocale();
  const copy = appCopy.canon.git;
  const { links, hosting } = useCanonGitLinks(epic);
  const shown = [...links].sort((a, b) => KIND_ORDER[a.kind] - KIND_ORDER[b.kind]);
  const online = useCanonOnlineLink(epic.project_id)?.state === "linked";
  return <KeyValueRow controls="plain" valueTextSize="caption" label={copy.label} value={
    <Stack inline align="row" justify="end" cross="center" gap="xs" wrap minWidth="0" maxWidth="full" data-test-class="canon-git-field">
      {shown.map(link => <GitLinkTag key={`${link.kind}:${link.repo}:${link.ref}`} link={link} problem={hosting?.problem} />)}
      <Tooltip wrap label={locked ?? (online ? copy.online : undefined)}><Box minWidth="0" shrink>
        <CanonGitPicker projectId={epic.project_id} links={links} problem={hosting?.problem} disabled={disabled || online}
          onChange={input => void onWrite(input)} />
      </Box></Tooltip>
    </Stack>} />;
}

function linkDetail(link: CanonGitShownLink) {
  if (link.kind === "pr") {
    const repo = link.repo.replace(/^github\.com\//u, "");
    return link.title ? `${link.title} · ${repo}` : repo;
  }
  if (link.kind === "commit") return link.title ?? link.ref;
  if (!link.pull) return link.ref;
  return `${link.ref} · #${link.pull.number}${link.title ? ` ${link.title}` : ""}`;
}

function GitLinkTag({ link, problem }: { link: CanonGitShownLink; problem: CanonGitProblem | null | undefined }) {
  const copy = appCopy.canon.git;
  const name = link.kind === "pr" ? `#${link.ref}` : link.kind === "branch" ? shortName(link.ref) : link.ref.slice(0, 7);
  const text = link.state ? `${name} ${copy.states[link.state]}` : name;
  const base = link.kind === "pr" ? link.pull?.base : undefined;
  const reason = link.state === "no_access" ? copy.noAccess
    : link.state === "unknown" && problem ? copy.problemDetails[problem] : undefined;
  const tone = link.state && link.state in TONES ? TONES[link.state as keyof typeof TONES] : "neutral";
  return <Tooltip wrap label={reason ?? linkDetail(link)}>
    <Stack inline minWidth="0" maxWidth="full">
      <Tag size="sm" icon={link.kind === "commit" ? undefined : <CanonGitIcon link={link} size="xs" />} tone={tone}>
        {base ? `${text} → ${shortName(base)}` : text}
      </Tag>
    </Stack>
  </Tooltip>;
}
