import { appCopy } from "@/app/copy.ts";
import { Button, ButtonContainer, CheckIcon, Tooltip, X } from "@/butler-ds";

/** Cancel and save of an inline field. */
export function InlineFieldActions({ saving, valid, onSave, onCancel }: { saving: boolean; valid: boolean; onSave: () => void; onCancel: () => void }) {
  const copy = appCopy.canon;
  return <ButtonContainer size="icon-sm" justify="end">
    <Tooltip label={copy.cancel}><Button size="icon-sm" variant="outline" aria-label={copy.cancel} disabled={saving} onClick={onCancel}><X size="sm" /></Button></Tooltip>
    <Tooltip label={copy.save}><Button size="icon-sm" aria-label={copy.save} disabled={saving || !valid} onClick={onSave}><CheckIcon size="sm" /></Button></Tooltip>
  </ButtonContainer>;
}
