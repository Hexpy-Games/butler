import { useMemo, useState } from "react";
import { diffArrays } from "diff";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { api } from "@/app/api.ts";
import type { CanonMcpProposal } from "@/app/canonApi.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
import { Box, Button, ButtonContainer, ChangedLineDiff, DisclosureRow, Stack, Tag, Typo, type ChangedLineDiffLine } from "@/butler-ds";
import { canonActorLabel } from "./canonActorLabel.ts";
import { EpicMarkdown } from "./EpicMarkdown.tsx";
import { useCanonPersonName } from "./useCanonPersonName.ts";
function proposalLines(current: string, proposed: string): ChangedLineDiffLine[] {
  let oldLine = 1, newLine = 1;
  const result: ChangedLineDiffLine[] = [];
  for (const part of diffArrays(current ? current.split("\n") : [], proposed ? proposed.split("\n") : [])) {
    for (const content of part.value) {
      if (part.removed) result.push({ type: "deleted", old_line: oldLine++, content });
      else if (part.added) result.push({ type: "added", new_line: newLine++, content });
      else { oldLine++; newLine++; }
    }
  }
  return result;
}
export function McpProposal({ proposal, kind, reload }: {
  proposal: CanonMcpProposal; kind: "new" | "change"; reload: () => Promise<void>;
}) {
  useAppLocale();
  const person = useCanonPersonName();
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(true);
  const copy = appCopy.canon.mcp;
  const actor = canonActorLabel(proposal.actor, person);
  const lines = useMemo(() => kind === "change" ? proposalLines(proposal.current_body ?? "", proposal.proposed_body) : [],
    [kind, proposal.current_body, proposal.proposed_body]);
  const resolve = async (outcome: "accepted" | "declined") => {
    if (busy) return;
    setBusy(true);
    try {
      const result = await api<{ ok?: boolean; error?: { code: string } }>(`/canon/proposals/${encodeURIComponent(proposal.id)}`, { method: "POST", body: JSON.stringify({ outcome }) });
      if (result.error?.code === "canon_conflict") notifyStatus(appCopy.canon.conflict);
      else if (result.error) throw new Error(appCopy.interfaceFeedback.requestFailed);
    } catch (error) {
      if ((error as { status?: number }).status === 409) { notifyStatus(appCopy.canon.conflict); }
      else notifyError(error, appCopy.interfaceFeedback.requestFailed);
    } finally {
      try { await reload(); } catch (error) { notifyError(error, appCopy.interfaceFeedback.requestFailed); }
      setBusy(false);
    }
  };
  const actions = <ButtonContainer size="sm" justify="end">
    <Button size="sm" variant="ghost" disabled={busy} onClick={() => void resolve("declined")}>{copy.deny}</Button>
    <Button size="sm" disabled={busy} onClick={() => void resolve("accepted")}>{copy.apply}</Button>
  </ButtonContainer>;
  if (kind === "new") {
    const firstLine = proposal.proposed_body.split(/\r?\n/u, 1)[0] ?? "";
    const title = firstLine.startsWith("# ") ? firstLine.slice(2) : proposal.summary;
    return <DisclosureRow title={title} meta={<Tag tone="warning">{appCopy.canon.pendingProposal}</Tag>}
      surface="plain" open={open} onToggle={() => setOpen(!open)} data-test-class="canon-mcp-proposal">
      <Box paddingStart="md"><Stack gap="sm">
        <Typo.Caption tone="secondary">{actor} · {proposal.summary}</Typo.Caption>
        <EpicMarkdown epicId="" description={proposal.proposed_body} density="compact" />
        {actions}
      </Stack></Box>
    </DisclosureRow>;
  }
  return <Stack gap="sm" data-test-class="canon-mcp-proposal">
    <Typo.Caption tone="secondary">{copy.proposal} · {actor} · {proposal.summary}</Typo.Caption>
    {proposal.current_body ? <ChangedLineDiff id={`proposal-${proposal.id}`} ariaLabel={copy.proposal} lines={lines} />
      : <EpicMarkdown epicId="" description={proposal.proposed_body} density="compact" />}
    {actions}
  </Stack>;
}
