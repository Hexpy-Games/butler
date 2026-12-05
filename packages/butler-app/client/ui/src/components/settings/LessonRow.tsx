import { useState, type KeyboardEvent } from "react";
import { appCopy } from "@/app/copy.ts";
import { Button, ButtonContainer, CheckIcon, ExpandableText, IconButton, Input, PencilLine, Stack, Switch, Textarea, Tooltip, X } from "@/butler-ds";
import type { Lesson } from "./hooks/useLessons";

export function LessonRow({ row, busy, editing, onEdit, onCancel, onToggle, onSave }: {
  row: Lesson; busy: boolean; editing: boolean;
  onEdit: () => void; onCancel: () => void; onToggle: () => void;
  onSave: (when: string, action: string) => Promise<boolean>;
}) {
  const [when, setWhen] = useState(row.when);
  const [action, setAction] = useState(row.do);
  const copy = appCopy.settings.memory;
  const { cancel, save } = appCopy.common;
  const valid = Boolean(when.trim() && action.trim() && (when.trim() !== row.when || action.trim() !== row.do));
  const submit = async () => {
    if (!busy && valid && await onSave(when, action)) onCancel();
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (!busy) onCancel();
    }
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void submit();
    }
  };
  if (editing) return <Stack gap="sm">
    <Input aria-label={copy.lessonWhen} value={when} disabled={busy} onChange={event => setWhen(event.target.value)} onKeyDown={onKeyDown} />
    <Textarea autoGrow autoFocus aria-label={copy.lessonDo} value={action} disabled={busy} onChange={event => setAction(event.target.value)} onKeyDown={onKeyDown} />
    <ButtonContainer size="icon-sm" justify="end">
      <Tooltip label={cancel}><Button size="icon-sm" variant="outline" aria-label={cancel} disabled={busy} onClick={onCancel}><X size="sm" /></Button></Tooltip>
      <Tooltip label={save}><Button size="icon-sm" aria-label={save} disabled={busy || !valid} onClick={() => void submit()}><CheckIcon size="sm" /></Button></Tooltip>
    </ButtonContainer>
  </Stack>;
  return <Stack align="row" cross="start" gap="md" data-test-class="lesson-row">
    <Stack.Item grow minWidth="0"><ExpandableText id={`lesson-text-${row.id}`} collapsedLines={1}
      meta={row.project_name ? `${row.project_name} · ${row.when}` : row.when}>{row.do}</ExpandableText></Stack.Item>
    <IconButton label={appCopy.canon.edit} disabled={busy} onClick={() => { setWhen(row.when); setAction(row.do); onEdit(); }}><PencilLine size="md" /></IconButton>
    <Switch checked={row.on} aria-label={copy.lessonUse} disabled={busy} onCheckedChange={onToggle} />
  </Stack>;
}
