import { useCallback, useMemo, useRef, useState } from "react";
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
import { DraftList, DraftQuestion, draftTime } from "./EpicDraftParts.tsx";
import { useEpicDrafts } from "./useEpicDrafts.ts";

/** Callers mount on open (and choose navigation after creation). */
export function EpicCreateDialog({ projectId, plans, defaultPlanId = null, onClose, onCreated, onRefresh }: {
  projectId: string; plans: CanonPlan[]; defaultPlanId?: string | null;
  onClose: () => void; onCreated: (epic: EpicDetail) => void; onRefresh: () => Promise<void>;
}) {
  useAppLocale();
  const [busy, setBusy] = useState(false);
  const [source, setSource] = useState(false);
  const [editor, setEditor] = useState<LexicalEditor | null>(null);
  const drafts = useEpicDrafts(projectId, plans, { title: "", description: "", plan: defaultPlanId, assignee: LOCAL_PERSON_ID, tags: [] }, busy);
  const { change, switching } = drafts;
  const { title, description, plan, assignee, tags } = drafts.form;
  const insertRef = useRef<((markdown: string) => void) | null>(null);
  const insert = useCallback((markdown: string) => insertRef.current?.(markdown), []);
  const attachments = useEpicAttachments(projectId, description, value => change({ description: value }), busy, insert);
  const { uploading } = attachments;
  const files = useMemo(() => [...drafts.files, ...attachments.files], [drafts.files, attachments.files]);
  const rawView = useCallback((raw: string) => <EpicMarkdown epicId="" description={raw} attachments={files} />, [files]);
  const compact = useMediaMatch(ADAPTIVE_MEDIA.compact);
  const submit = async () => {
    if (!title.trim() || busy || uploading || switching) return;
    setBusy(true);
    try {
      await drafts.settled();
      const epic = await createCanonEpic(projectId, { title: title.trim(), description: drafts.latest().description, plan_id: plan, assignee, tags: tags.map(tag => tag.id) });
      void drafts.finish(); notifyStatus(appCopy.canon.created); onCreated(epic); onClose();
    } catch (error) { await canonWriteFailure(error, onRefresh); }
    finally { setBusy(false); }
  };
  const attach = { pick: attachments.pick, disabled: busy || uploading,
    tooltip: uploading ? appCopy.canon.uploadingFile : busy ? appCopy.canon.saving : undefined };
  if (!drafts.loaded) return null;
  if (drafts.question) return <DraftQuestion draft={drafts.question} onContinue={drafts.resume} onNew={drafts.startNew} onClose={onClose} />;
  return <Dialog open onOpenChange={open => { if (!open && !busy) void drafts.close(onClose); }}>
    <DialogContent size="lg" layout="scroll-body" height="full" maxHeight={compact ? "full" : "3/5"} closeLabel={appCopy.canon.close} aria-describedby={undefined}>
      <Header savedAt={drafts.savedAt} failed={drafts.failed} />
      <ScrollArea fill><Stack gap="md">
        <Typo.PanelTitle as="div"><Input variant="underline" id="canon-create-title" aria-label={appCopy.canon.title} placeholder={appCopy.canon.titlePlaceholder}
          autoFocus maxLength={120} value={title} onChange={event => change({ title: event.target.value })}
          onKeyDown={event => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
            event.preventDefault();
            void submit();
          }} /></Typo.PanelTitle>
        <Properties projectId={projectId} plans={plans} plan={plan} setPlan={plan => change({ plan })} assignee={assignee}
          setAssignee={assignee => change({ assignee })} tags={tags} setTags={tags => change({ tags })} busy={busy} />
        <MarkdownEditor key={`${drafts.formKey}-${source ? "source" : "rich"}`} value={description} onChange={value => change({ description: value })} onEdit={drafts.edit} label={appCopy.canon.description}
          placeholder={appCopy.canon.descriptionPlaceholder} disabled={busy} source={source} files={files} refreshFiles={drafts.refreshFiles}
          rawView={rawView} drop={attachments.drop} onEditor={setEditor} insertRef={insertRef} />
      </Stack></ScrollArea>
      {/* A list used during 만들기 or an upload would act on another draft. */}
      <DialogFooter><DraftList disabled={busy || uploading || switching} drafts={drafts.drafts} onSelect={draft => void drafts.select(draft)} onRemove={id => void drafts.remove(id)} compact={compact}>
        {list => <Stack align={compact ? "column" : "row"} cross={compact ? "stretch" : "center"} justify="between" gap="sm" wrap={!compact} grow>
          {/* The other editor starts from the text typed so far. */}
          <Stack.Item><EditorToolbar editor={source ? null : editor} source={source} onSource={next => { drafts.latest(); setSource(next); }} attach={attach} disabled={busy} /></Stack.Item>
          <Stack.Item><ButtonContainer size="sm" justify="end">
            {list}
            <Tooltip label={drafts.blank ? appCopy.canon.drafts.empty : undefined}>
              <Button size="sm" variant="outline" type="button" disabled={busy || uploading || switching || drafts.blank}
                onClick={() => void drafts.keep(onClose)}>{appCopy.canon.drafts.keep}</Button>
            </Tooltip>
            <Tooltip label={!title.trim() ? appCopy.canon.titleRequired : undefined}>
              <Button size="sm" type="button" disabled={busy || uploading || switching || !title.trim()} onClick={() => void submit()}>{appCopy.canon.create}</Button>
            </Tooltip>
          </ButtonContainer></Stack.Item>
        </Stack>}
      </DraftList></DialogFooter>
      {attachments.picker}
    </DialogContent>
  </Dialog>;
}

function Header({ savedAt, failed }: { savedAt: string | null; failed: boolean }) {
  const copy = appCopy.canon.drafts;
  return <DialogHeader><Stack align="row" cross="center" gap="sm" wrap={false}>
    <DialogTitle>{appCopy.canon.newEpic}</DialogTitle>
    {failed ? <Typo.Caption tone="secondary" role="status">{copy.notSaved}</Typo.Caption>
      : savedAt ? <Typo.Caption tone="secondary">{copy.saved(draftTime(savedAt))}</Typo.Caption> : null}
  </Stack></DialogHeader>;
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
      <Box shrink={false}><CanonTagsField row unsaved projectId={projectId} value={tags} onChange={setTags} disabled={busy} /></Box></Stack>
  </Stack>;
}
