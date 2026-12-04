import type { ReactNode } from "react";
import { appCopy } from "@/app/copy";
import { Button, CopyButton, Input, MetaList, Spinner, Stack, Tag, Typo } from "@/butler-ds";
import { formatArtifactSize } from "../artifacts/artifactDisplay";
import { openLink } from "../browser/browserBridge";
import type { ShareTarget } from "./libraryDialogs";
import { ShareAccessSelect } from "./ShareAccessSelect";
import type { usePublishDialog } from "./usePublishDialog";

export type SharePanelState = ReturnType<typeof usePublishDialog>;
interface SharePanelBody { content: ReactNode; footer: ReactNode }

export function sharePanelBody({ older }: ShareTarget, state: SharePanelState, signIn: () => void): SharePanelBody {
  const { stage, pages, preview, url, busy, access, publish } = state;
  const copy = appCopy.publishing;
  if (stage === "loading") return { content: <Spinner />, footer: null };
  if (stage === "failed") return { content: null, footer: null };
  if (stage === "signedOut") return { content: <Typo.Caption tone="secondary">{copy.shareSignIn}</Typo.Caption>,
    footer: <Button size="sm" onClick={signIn}>{appCopy.butlerAccount.signIn}</Button> };
  if (stage === "takenDown") return { content: <>
    <Stack align="row"><Tag tone="warning">{copy.takenDown}</Tag></Stack>
    <Typo.Caption tone="secondary">{copy.shareTakenDown}</Typo.Caption>
  </>, footer: null };
  const linked = stage === "published" || stage === "updating";
  const meta = pages ? <MetaList items={[
    ...(preview?.file_count === undefined ? [] : [
      { label: copy.filesLabel, value: copy.files(preview.file_count, formatArtifactSize(preview.size_bytes ?? 0)) },
    ]),
    { label: copy.shareUsage, value: copy.usage(pages.used, pages.limit) },
  ]} /> : null;
  const select = <ShareAccessSelect value={access} disabled={busy} onChange={(next) => void state.setAccess(next)} />;
  const hint = <Typo.Caption tone="secondary">{access === "link" ? copy.publicHint : copy.shareOnlyMeHint}</Typo.Caption>;
  const badge = access === "link" && pages?.badge ? <Typo.Caption tone="secondary">{copy.badgeNote}</Typo.Caption> : null;
  const latest = older ? <Typo.Caption tone="secondary">{copy.shareLatest}</Typo.Caption> : null;
  const uploading = busy ? <Spinner size={14} /> : undefined;
  if (!linked) return {
    content: <>{select}{hint}{meta}{badge}{latest}</>,
    footer: <Button size="sm" disabled={busy} iconStart={uploading} text={busy ? copy.uploading : copy.createLink} onClick={publish} />,
  };
  return { content: <>
    {select}
    <Stack align="row" gap="sm" cross="center" wrap={false}>
      <Stack grow minWidth="0"><Input readOnly value={url} aria-label={copy.link} /></Stack>
      <CopyButton label={copy.copyLink} copiedLabel={copy.linkCopied} text={url} />
    </Stack>
    {hint}{meta}{latest}
  </>, footer: <>
    <Button size="sm" variant="ghost" disabled={busy} text={copy.shareStop} onClick={() => void state.stop()} />
    <Button size="sm" variant="outline" disabled={busy} onClick={() => void openLink(url)}>{copy.open}</Button>
    <Button size="sm" disabled={busy} iconStart={uploading} text={stage === "updating" ? copy.uploading : copy.update} onClick={publish} />
  </> };
}
