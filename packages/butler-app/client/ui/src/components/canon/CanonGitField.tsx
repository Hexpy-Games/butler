import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { EpicDetail, EpicInput } from "@/app/canonApi.ts";
import { useCanonOnlineLink } from "@/app/canonOnline.ts";
import { Box, GitBranch, GitMerge, KeyValueRow, Stack, Tag, Tooltip } from "@/butler-ds";
import { CanonGitPicker } from "./CanonGitPicker.tsx";
import { useCanonGitLinks, type CanonGitShownLink } from "./useCanonGit.ts";

/** A Tag never wraps or truncates, so a long branch name is cut in its middle. */
const shortName = (name: string) => name.length > 32 ? `${name.slice(0, 16)}…${name.slice(-15)}` : name;

export function CanonGitField({ epic, disabled, locked, onWrite }: {
  epic: EpicDetail; disabled: boolean; locked?: string; onWrite: (input: EpicInput) => Promise<boolean>;
}) {
  useAppLocale();
  const copy = appCopy.canon.git;
  const links = useCanonGitLinks(epic);
  const online = useCanonOnlineLink(epic.project_id)?.state === "linked";
  return <KeyValueRow valueTextSize="caption" label={copy.label} value={
    <Stack inline align="row" justify="end" cross="center" gap="xs" wrap minWidth="0" maxWidth="full" data-test-class="canon-git-field">
      {links.map(link => <GitLinkTag key={`${link.kind}:${link.ref}`} link={link} />)}
      <Tooltip wrap label={locked ?? (online ? copy.online : undefined)}><Box minWidth="0" shrink>
        <CanonGitPicker projectId={epic.project_id} links={links} disabled={disabled || online}
          onChange={input => void onWrite(input)} />
      </Box></Tooltip>
    </Stack>} />;
}

function GitLinkTag({ link }: { link: CanonGitShownLink }) {
  const copy = appCopy.canon.git;
  const branch = link.kind === "branch";
  const name = branch ? shortName(link.ref) : link.ref.slice(0, 7);
  const icon = link.state === "merged" ? <GitMerge size="xs" /> : <GitBranch size="xs" />;
  return <Tooltip wrap label={branch ? link.ref : link.title ?? link.ref}>
    <Stack inline minWidth="0" maxWidth="full">
      <Tag size="sm" icon={branch ? icon : undefined} tone={link.state === "merged" ? "success" : link.state === "missing" ? "warning" : "neutral"}>
        {link.state ? `${name} ${copy.states[link.state]}` : name}
      </Tag>
    </Stack>
  </Tooltip>;
}
