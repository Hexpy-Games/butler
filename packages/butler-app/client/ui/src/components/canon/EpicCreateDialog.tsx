import { useCallback, useRef, useState } from "react";
import type { LexicalEditor } from "lexical";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { createCanonEpic, type CanonPlan, type EpicDetail, type EpicTag } from "@/app/canonApi.ts";
import { notifyStatus } from "@/app/notifications.ts";
import { ADAPTIVE_MEDIA, Box, Button, ButtonContainer, Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle, Input, ScrollArea, Stack,
  Tooltip, Typo, useMediaMatch } from "@/butler-ds";
import { EditorToolbar } from "../editor/EditorToolbar.tsx";
import { MarkdownEditor } from "../editor/MarkdownEditor.tsx";
import { useEpicAttachments } from "./useEpicAttachments.tsx";
import { CanonTagsField } from "./CanonTagsField.tsx";
import { CanonPlanSelect } from "./CanonPlanSelect.tsx";
import { CanonPersonSelect } from "./CanonPersonSelect.tsx";
import { EpicMarkdown } from "./EpicMarkdown.tsx";
import { LOCAL_PERSON_ID } from "./localPerson.ts";
import { canonWriteFailure } from "./canonFeedback.ts";

// A task that does not exist yet has no owner to re-sign its file links from.
const noRefresh = async () => undefined;

/** Callers mount on open (and choose navigation after creation). */
export function EpicCreateDialog({ projectId, plans, defaultPlanId = null, onClose, onCreated, onRefresh }: {
  projectId: string; plans: CanonPlan[]; defaultPlanId?: string | null;
  onClose: () => void; onCreated: (epic: EpicDetail) => void; onRefresh: () => Promise<void>;
}) {
  useAppLocale();
  const [tags, setTags] = useState<EpicTag[]>([]);
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [plan, setPlan] = useState(defaultPlanId);
  const [assignee, setAssignee] = useState<string | null>(LOCAL_PERSON_ID);
  const [busy, setBusy] = useState(false);
  const [source, setSource] = useState(false);
  const [editor, setEditor] = useState<LexicalEditor | null>(null);
  const insertRef = useRef<((markdown: string) => void) | null>(null);
  const insert = useCallback((markdown: string) => insertRef.current?.(markdown), []);
  const attachments = useEpicAttachments(projectId, description, setDescription, busy, insert);
  const { files, uploading } = attachments;
  const rawView = useCallback((raw: string) => <EpicMarkdown epicId="" description={raw} attachments={files} />, [files]);
  const compact = useMediaMatch(ADAPTIVE_MEDIA.compact);
  const submit = async () => {
    if (!title.trim() || busy || uploading) return;
    setBusy(true);
    try {
      const epic = await createCanonEpic(projectId, { title: title.trim(), description, plan_id: plan, assignee, tags: tags.map(tag => tag.id) });
      notifyStatus(appCopy.canon.created); onCreated(epic); onClose();
    } catch (error) { await canonWriteFailure(error, onRefresh); }
    finally { setBusy(false); }
  };
  const attach = { pick: attachments.pick, disabled: busy || uploading,
    tooltip: uploading ? appCopy.canon.uploadingFile : busy ? appCopy.canon.saving : undefined };
  return <Dialog open onOpenChange={open => { if (!open && !busy) onClose(); }}>
    <DialogContent size="lg" layout="scroll-body" height="full" maxHeight={compact ? "full" : "3/5"} closeLabel={appCopy.canon.close} aria-describedby={undefined}>
      <DialogHeader><DialogTitle>{appCopy.canon.newEpic}</DialogTitle></DialogHeader>
      <ScrollArea fill><Stack gap="md">
        <Typo.PanelTitle as="div"><Input variant="underline" id="canon-create-title" aria-label={appCopy.canon.title} placeholder={appCopy.canon.titlePlaceholder}
          autoFocus maxLength={120} value={title} onChange={event => setTitle(event.target.value)}
          onKeyDown={event => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
            event.preventDefault();
            void submit();
          }} /></Typo.PanelTitle>
        <Properties projectId={projectId} plans={plans} plan={plan} setPlan={setPlan} assignee={assignee} setAssignee={setAssignee}
          tags={tags} setTags={setTags} busy={busy} />
        <MarkdownEditor key={source ? "source" : "rich"} value={description} onChange={setDescription} label={appCopy.canon.description}
          placeholder={appCopy.canon.descriptionPlaceholder} disabled={busy} source={source} files={files} refreshFiles={noRefresh}
          rawView={rawView} drop={attachments.drop} onEditor={setEditor} insertRef={insertRef} />
      </Stack></ScrollArea>
      <DialogFooter><Stack align={compact ? "column" : "row"} cross={compact ? "stretch" : "center"} justify="between" gap="sm" wrap={!compact} grow>
        <Stack.Item><EditorToolbar editor={source ? null : editor} source={source} onSource={setSource} attach={attach} disabled={busy} /></Stack.Item>
        <Stack.Item><ButtonContainer size="sm" justify="end">
          <Tooltip label={!title.trim() ? appCopy.canon.titleRequired : undefined}>
            <Button size="sm" type="button" disabled={busy || uploading || !title.trim()} onClick={() => void submit()}>{appCopy.canon.create}</Button>
          </Tooltip>
        </ButtonContainer></Stack.Item>
      </Stack></DialogFooter>
      {attachments.picker}
    </DialogContent>
  </Dialog>;
}

function Properties({ projectId, plans, plan, setPlan, assignee, setAssignee, tags, setTags, busy }: {
  projectId: string; plans: CanonPlan[]; plan: string | null; setPlan: (value: string | null) => void;
  assignee: string | null; setAssignee: (value: string | null) => void; tags: EpicTag[]; setTags: (value: EpicTag[]) => void; busy: boolean;
}) {
  return <Stack align="row" cross="center" gap="md" wrap>
    <Stack align="row" cross="center" gap="xs" shrink={false}><Typo.Caption>{appCopy.canon.plan}</Typo.Caption>
      <Box shrink={false}><CanonPlanSelect compact id="canon-create-plan" plans={plans} value={plan} onChange={setPlan} disabled={busy} /></Box></Stack>
    <Stack align="row" cross="center" gap="xs" shrink={false}><Typo.Caption>{appCopy.canon.assignee}</Typo.Caption>
      <Box shrink={false}><CanonPersonSelect compact id="canon-create-assignee" value={assignee} onChange={setAssignee} disabled={busy} /></Box></Stack>
    <Stack align="row" cross="center" gap="xs" shrink={false}><Typo.Caption>{appCopy.canon.tags.label}</Typo.Caption>
      <Box shrink={false}><CanonTagsField row projectId={projectId} value={tags} onChange={setTags} disabled={busy} /></Box></Stack>
  </Stack>;
}
