import { apiErrorCode } from "@/app/api.ts";
import { CanonProposalChanges } from "./CanonProposalChanges.tsx";
import { useState } from "react";
import { Box, Button, ButtonContainer, Card, Section, Skeleton, Stack, Tag, Tooltip, Typo } from "@/butler-ds";
import { openCanonEpic } from "./canonNavigation.ts";
import { ChatEpicCards } from "./ChatEpicCards.tsx";
import { useButlerStore } from "@/app/store.ts";
import { receiptEpicIds, resolveCanonProposal, type CanonProposal, type ReplyProposal } from "@/app/canonProposals.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
import { appCopy } from "@/app/copy.ts";
import { MessageAttachments } from "../conversation/MessageAttachments.tsx";
import { EpicMarkdown } from "./EpicMarkdown.tsx";
import { CanonProposalProject } from "./CanonProposalProject.tsx";
import { CanonProposalFact } from "./CanonProposalFact.tsx";
import { CanonPriorityTag } from "./CanonPriorityTag.tsx";
import { canonProposalCopy } from "./canonProposalCopy.ts";
import type { CanonProposalGitRef } from "../../../../../../butler-protocol/src/canon-proposal-contracts.ts";
import type { AnswerBlockSet } from "../../../../../../butler-protocol/src/app-contracts";
import { parseAnswerBlocks } from "../../../../../../butler-protocol/src/answer-blocks-parse";

const projectOf = (p: CanonProposal) => "id" in p.project ? p.project.id ?? null : null;
/** A reply's proposals: drafts and other settled rows stay one per proposal; applied ones merge into one receipt per project. */
export function CanonProposalCards({ proposals, refresh, sessionId, projectId, answer }: {
  proposals: readonly ReplyProposal[]; refresh: (id: string) => Promise<void>; sessionId: string; projectId: string | null; answer?: AnswerBlockSet[];
}) {
  const applied = proposals.find((p): p is CanonProposal => p.state === "applied");
  // A proposal still being read waits under the project the answer lists its 과제 in, else in the box that is already there.
  const placeOf = (p: ReplyProposal) => p.state === "reading" ? listedProject(answer, p.ids) ?? (applied ? projectOf(applied) : null) : projectOf(p);
  const receipts = proposals.filter(p => p.state === "applied" || p.state === "reading");
  return <>{proposals.map(p => {
    if (p.state !== "applied" && p.state !== "reading") return <Proposal key={p.proposal_id} proposal={p} sessionId={sessionId} projectId={projectId} refresh={() => refresh(p.proposal_id)} />;
    const group = receipts.filter(other => placeOf(other) === placeOf(p));
    return group[0] === p ? <AppliedReceipt key={p.proposal_id} proposals={group} answer={answer} /> : null;
  })}</>;
}
/** The project the answer lists these 과제 under, for a box whose proposals are still being read. */
const listedProject = (answer: AnswerBlockSet[] | undefined, ids: readonly string[]) => answer
  ?.flatMap(set => parseAnswerBlocks(set?.spec)?.blocks ?? [])
  .flatMap(block => block.type === "epics" && block.ids.some(id => ids.includes(id)) ? [block.project_id] : [])[0] ?? null;
const gitNames = (links: CanonProposalGitRef[]) => links.map(link => link.kind === "commit" ? link.ref.slice(0, 7) : link.ref).join(", ");
function AppliedReceipt({ proposals, answer }: { proposals: ReplyProposal[]; answer?: AnswerBlockSet[] }) {
  const copy = canonProposalCopy();
  const applied = proposals.filter((p): p is CanonProposal => p.state === "applied");
  const reading = applied.length < proposals.length;
  const ids = receiptEpicIds(proposals);
  const project = applied.length ? projectOf(applied[0]) : listedProject(answer, ids);
  return <Box surface="muted" border="hairline" radius="panel" padding="md" data-test-class="canon-proposal-card" data-proposal-id={proposals[0].proposal_id} data-state={reading ? "reading" : "applied"}>
    <Section title={applied.length ? copy.receipt(applied.flatMap(p => p.changes)) : <Skeleton width="1/3" height="title" />} actions={<ButtonContainer size="sm" justify="end">
      <Button size="sm" variant="outline" onClick={() => { if (project) openCanonEpic(project, ids[0]); }}>{copy.open}</Button>
    </ButtonContainer>}>
      {(project || reading) && ids.length > 0 && <ChatEpicCards projectId={project} ids={ids} reading={reading} />}
    </Section>
  </Box>;
}
function Proposal({ proposal: p, sessionId, projectId, refresh }: {
  proposal: CanonProposal; sessionId: string; projectId: string | null; refresh: () => Promise<void>;
}) {
  const copy = canonProposalCopy();
  const [busy, setBusy] = useState(false);
  const [target, setTarget] = useState("new_name" in p.project ? "@new" : p.project.id ?? "@new");
  const [name, setName] = useState("new_name" in p.project ? p.project.new_name : "");
  const projects = useButlerStore(state => state.navigation.projects);
  // Git links name branches of one repository, so the proposal's project is fixed.
  const chooseProject = !p.epics.some(epic => epic.git) && (!projectId || !("id" in p.project) || p.project.id !== projectId);
  const projectName = target === "@new" ? `${copy.newProject}: ${name}` : projects.find(project => project.id === target)?.display_name ?? ("name" in p.project ? p.project.name : "");
  const deletes = p.changes.some(change => change.op === "epic.delete");
  const mixedDelete = deletes && p.changes.some(change => change.op !== "epic.delete");
  const creates = p.changes.some(change => change.op === "epic.create");
  const apply = async (outcome: "accepted" | "declined") => {
    setBusy(true);
    try {
      const result = await resolveCanonProposal(p.proposal_id, outcome, !chooseProject ? undefined : target === "@new" ? { new_name: name } : { project_id: target });
      if (!result.ok) notifyStatus(result.error?.code === "canon_not_found" ? appCopy.canon.deletion.missing : appCopy.canon.conflict, { tone: "error" });
      await refresh();
    } catch (error) {
      if (apiErrorCode(error) === "running") notifyStatus(appCopy.canon.deletion.running, { tone: "error" });
      else notifyError(error, appCopy.interfaceFeedback.requestFailed);
    }
    finally { setBusy(false); }
  };
  if (p.state !== "open") return <Card padding="sm" data-test-class="canon-proposal-card" data-proposal-id={p.proposal_id} data-state={p.state}>
    <Typo.Caption>{p.state === "cancelled" ? copy.cancelled : p.state === "superseded" ? copy.superseded : copy.stale}</Typo.Caption>
  </Card>;
  const empty = chooseProject && target === "@new" && !name.trim();
  return <Card radius="lg" data-test-class="canon-proposal-card" data-proposal-id={p.proposal_id} data-state={p.state}>
    <Stack gap="lg">
      <Stack gap="md">
        <Typo.Caption tone="tertiary">{creates && !deletes ? copy.draft : copy.changes}</Typo.Caption>
        <Typo.Caption>{creates ? copy.target(p.plan?.title, target === "@new" ? name : undefined) : p.target_label}</Typo.Caption>
        {p.epics.map((epic, index) => {
          const description = epic.description.replace(/!?\[[^\]]*\]\(attachment:[^)]+\)/giu, "");
          return <Stack key={index} gap="sm">
            <Typo.PanelTitle wrap="anywhere">{epic.title}</Typo.PanelTitle>
            {description.trim() && <EpicMarkdown epicId="" description={description} density="compact" />}
            {(typeof epic.priority === "number" || epic.tags.length > 0) && <Stack align="row" gap="xs" wrap>
              {typeof epic.priority === "number" && <CanonPriorityTag level={epic.priority} />}
              {epic.tags.map((tag, index) => <Tag key={tag.id ?? index} tone={tag.color} size="sm">{tag.name}</Tag>)}
            </Stack>}
            {Boolean(epic.git?.added.length) && <CanonProposalFact label={appCopy.canon.git.added} value={gitNames(epic.git!.added)} />}
            {Boolean(epic.git?.removed.length) && <CanonProposalFact label={appCopy.canon.git.removed} value={gitNames(epic.git!.removed)} />}
            <MessageAttachments attachments={epic.attachments} sessionId={sessionId} />
          </Stack>;
        })}
        <CanonProposalChanges changes={p.changes} />
      </Stack>
      {chooseProject ? <CanonProposalProject value={target} name={name} busy={busy} onSelect={setTarget} onName={setName} />
        : <CanonProposalFact label={copy.project} value={projectName} />}
      <ButtonContainer size="sm" justify="end">
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => void apply("declined")}>{copy.cancel}</Button>
        <Tooltip wrap label={empty ? copy.name : undefined}><Button size="sm" variant={deletes ? "destructive" : "default"} disabled={busy} aria-disabled={empty || undefined} onClick={() => void apply("accepted")}>{deletes ? mixedDelete ? creates ? copy.addDelete : copy.changeDelete : copy.deleteEpic : creates ? copy.add : copy.apply}</Button></Tooltip>
      </ButtonContainer>
    </Stack>
  </Card>;
}
