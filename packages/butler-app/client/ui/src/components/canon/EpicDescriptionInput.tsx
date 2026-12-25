import { useCallback, useEffect, useMemo, useState, type MutableRefObject } from "react";
import type { LexicalEditor } from "lexical";
import { appCopy } from "@/app/copy.ts";
import { getCanonEpic, type EpicDetail } from "@/app/canonApi.ts";
import { absoluteGatewayUrl, messageFileSource, rememberSignedFileUrls } from "@/app/messageFileUrls.ts";
import { AttachmentList, Box, ScrollArea, Stack } from "@/butler-ds";
import { EditorToolbar } from "../editor/EditorToolbar.tsx";
import { MarkdownEditor } from "../editor/MarkdownEditor.tsx";
import { draftText, useCanonInlineUploads, type InlineDraft } from "./CanonInlineDraft.tsx";
import { epicAttachmentReferences } from "./epicAttachmentReferences.ts";
import { EpicMarkdown } from "./EpicMarkdown.tsx";
import { InlineFieldActions } from "./InlineFieldActions.tsx";
import { useEpicAttachments } from "./useEpicAttachments.tsx";

export function EpicDescriptionInput({ epic, draft, busy, onChange, onEdit, onAppend, onSave, onCancel, focusRef }: {
  epic: EpicDetail; draft: InlineDraft; /** A write is running; uploads are not counted. */ busy: boolean;
  onChange: (value: string) => void; onEdit: (read: () => string) => void; onAppend: (markdown: string) => void; onSave: () => void; onCancel: () => void;
  focusRef: MutableRefObject<(() => void) | null>;
}) {
  const copy = appCopy.canon;
  const [source, setSource] = useState(false);
  const [editor, setEditor] = useState<LexicalEditor | null>(null);
  const insertRef = useCanonInlineUploads()[2];
  // An upload can finish while the pane reloads and no editor is mounted: its reference then goes to the end of the text.
  const insert = (markdown: string) => { if (insertRef.current) insertRef.current(markdown); else onAppend(markdown); };
  const attachments = useEpicAttachments(epic.project_id, busy, insert);
  const saving = busy || attachments.uploading;
  const files = useMemo(() => [...(epic.attachments ?? []), ...attachments.files], [epic.attachments, attachments.files]);
  const refreshFiles = useCallback(async () => rememberSignedFileUrls(await getCanonEpic(epic.id)), [epic.id]);
  const rawView = useCallback((raw: string) => <EpicMarkdown epicId={epic.id} description={raw} attachments={files} />, [epic.id, files]);
  // The rich editor reads its text when it opens.
  const opened = useMemo(() => draftText(draft), [source]);
  const save = () => { if (!saving) onSave(); };
  const cancel = () => { if (!saving) onCancel(); };
  useEffect(() => focusRef.current?.(), []);
  // In the rich editor the files show in the text itself.
  const references = source ? epicAttachmentReferences(draft.value) : null;
  const items = references ? [...new Map(files.map(file => [file.file_id, file])).values()]
    .filter(file => references.has(file.file_id))
    .map(file => ({ id: file.file_id, name: file.safe_name, href: messageFileSource(file) ? absoluteGatewayUrl(messageFileSource(file)!) : undefined })) : [];
  const field = <MarkdownEditor key={source ? "source" : "rich"} value={source ? draft.value : opened} label={copy.description}
    placeholder={copy.descriptionPlaceholder} disabled={busy} source={source} files={files} refreshFiles={refreshFiles} rawView={rawView}
    drop={attachments.drop} onEditor={setEditor} insertRef={insertRef} focusRef={focusRef} onSave={save} onCancel={cancel}
    onChange={onChange} onEdit={read => onEdit(read)} />;
  return <>
    {/* A long text scrolls in place, so save and cancel stay near. */}
    {source ? field : <ScrollArea maxHeight="sm">{field}</ScrollArea>}
    <Stack align="row" justify="between" cross="center" gap="xs" wrap>
      <EditorToolbar editor={source ? null : editor} source={source} onSource={next => { onChange(draftText(draft)); setSource(next); }} disabled={busy}
        attach={{ pick: attachments.pick, disabled: saving, tooltip: attachments.uploading ? copy.uploadingFile : busy ? copy.saving : undefined }} />
      <Box grow><InlineFieldActions saving={saving} valid onSave={save} onCancel={cancel} /></Box>
    </Stack>
    {(items.length > 0 || attachments.pendingFile) && <AttachmentList items={[...items,
      ...(attachments.pendingFile ? [{ id: "upload", name: attachments.pendingFile.name, upload: "uploading" as const }] : [])]} />}
    {attachments.picker}
  </>;
}
