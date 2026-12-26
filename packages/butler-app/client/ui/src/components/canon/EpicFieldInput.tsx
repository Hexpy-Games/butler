import type { MutableRefObject } from "react";
import { appCopy } from "@/app/copy.ts";
import type { EpicDetail } from "@/app/canonApi.ts";
import { Box, Input, Presence, Stack, Typo } from "@/butler-ds";
import type { InlineDraft } from "./CanonInlineDraft.tsx";
import { EpicDescriptionInput } from "./EpicDescriptionInput.tsx";
import { InlineFieldActions } from "./InlineFieldActions.tsx";

export function EpicFieldInput({ epic, draft, busy, valid, onChange, onEdit, onAppend, onSave, onCancel, onStay, focusRef }: {
  epic: EpicDetail; draft: InlineDraft; busy: boolean; valid: boolean;
  onChange: (value: string) => void; onEdit: (read: () => string) => void; onAppend: (markdown: string) => void; onSave: () => Promise<boolean>; onCancel: () => void;
  onStay: () => void; focusRef: MutableRefObject<(() => void) | null>;
}) {
  const copy = appCopy.canon, { field, value, current, base } = draft;
  return <Presence present motion="fade"><Stack gap="sm" data-canon-inline-editor onFocus={onStay}>
    {field === "description" ? <EpicDescriptionInput epic={epic} draft={draft} busy={busy} onChange={onChange} onEdit={onEdit} onAppend={onAppend}
      onSave={() => void onSave()} onCancel={onCancel} focusRef={focusRef} />
      : <Stack align="row" cross="center" gap="xs"><Box grow minWidth="0"><Input autoFocus aria-label={copy[field]} value={value} disabled={busy}
        onChange={event => onChange(event.target.value)}
        onKeyDown={event => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (!busy) onCancel(); }
          if (event.key === "Enter") { event.preventDefault(); if (!busy) void onSave(); }
        }} /></Box><InlineFieldActions saving={busy} valid={valid} onSave={() => { if (!busy) void onSave(); }} onCancel={onCancel} /></Stack>}
    {current && <Stack gap="xs" role="status">
      <Typo.Caption>{copy.inlineEdit.current}</Typo.Caption>
      {(["title", "description"] as const).filter(key => key === field || current[key] !== base[key]).map(key =>
        <Typo.Caption key={key} wrap="pre">{copy[key]}: {current[key] || copy.noDescription}</Typo.Caption>)}
    </Stack>}
  </Stack></Presence>;
}
