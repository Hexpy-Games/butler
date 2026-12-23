import { useMemo, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { api } from "@/app/api.ts";
import type { CanonMcpProposal } from "@/app/canonApi.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
import {
  Button, ButtonContainer, CircleAlert, Dialog, DialogContent,
  DialogDescription, DialogHeader, DialogTitle, DocumentReader, Stack, Typo,
} from "@/butler-ds";
import { canonActorLabel } from "./canonActorLabel.ts";
import { SpecChangeList } from "./SpecChangeList.tsx";
import { specChanges } from "./specChanges.ts";
import { useCanonPersonName } from "./useCanonPersonName.ts";

export function PendingProposalMark() {
  return <Typo.Caption tone="warning" weight="medium" data-test-class="canon-pending-proposal">
    <Stack as="span" align="row" cross="center" gap="xs" inline>
      <CircleAlert size="sm" aria-hidden />
      {appCopy.canon.pendingProposal}
    </Stack>
  </Typo.Caption>;
}

export function McpProposal({ proposal, kind, reload }: {
  proposal: CanonMcpProposal; kind: "new" | "change"; reload: () => Promise<void>;
}) {
  useAppLocale();
  const person = useCanonPersonName();
  const [busy, setBusy] = useState(false);
  const [reading, setReading] = useState(false);
  const copy = appCopy.canon.mcp;
  const actor = canonActorLabel(proposal.actor, person);
  const firstLine = proposal.proposed_body.split(/\r?\n/u, 1)[0] ?? "";
  const title = firstLine.startsWith("# ") ? firstLine.slice(2) : proposal.summary;
  const changes = useMemo(() => kind === "change" ? specChanges(proposal.current_body ?? "", proposal.proposed_body) : [],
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
      setReading(false);
      setBusy(false);
    }
  };
  const actions = <ButtonContainer size="default" justify="end" grow>
    <Button variant="ghost" disabled={busy} onClick={() => void resolve("declined")}>{copy.decline}</Button>
    <Button disabled={busy} onClick={() => void resolve("accepted")}>{copy.apply}</Button>
  </ButtonContainer>;
  const reader = <Dialog open={reading} onOpenChange={setReading}>
    <DialogContent closeLabel={appCopy.common.close} size="xl" layout="scroll-body" data-test-class="canon-mcp-proposal-reader">
      <DocumentReader
        header={<DialogHeader>
          <DialogDescription>{kind === "new" ? copy.newSpec : copy.proposal}</DialogDescription>
          <DialogTitle asChild><Typo.H2>{title}</Typo.H2></DialogTitle>
        </DialogHeader>}
        facts={[
          { id: "proposer", label: copy.proposer, value: actor },
          { id: "summary", label: copy.summary, value: proposal.summary },
          ...(proposal.approval?.removed.length ? [{ id: "removed", label: copy.removedCriteria, value: proposal.approval.removed.join(", ") }] : []),
          ...(proposal.approval?.changed.length ? [{ id: "changed", label: copy.changedCriteria, value: proposal.approval.changed.join(", ") }] : []),
        ]}
        action={actions}
      >
        {kind === "change"
          ? <SpecChangeList changes={changes} />
          : <Typo.Body as="div" wrap="pre" literal>{proposal.proposed_body}</Typo.Body>}
      </DocumentReader>
    </DialogContent>
  </Dialog>;
  return <Stack gap="xs" data-test-class="canon-mcp-proposal">
    <Typo.Body truncate>{kind === "new" ? title : copy.proposal}</Typo.Body>
    <PendingProposalMark />
    <Typo.Caption tone="secondary">{actor} · {proposal.summary}</Typo.Caption>
    <ButtonContainer size="sm" justify="end">
      <Button size="sm" variant="outline" onClick={() => setReading(true)}>{copy.review}</Button>
    </ButtonContainer>
    {reader}
  </Stack>;
}
