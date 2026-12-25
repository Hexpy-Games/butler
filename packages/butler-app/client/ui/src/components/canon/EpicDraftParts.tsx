import { useState, type ReactElement, type ReactNode } from "react";
import type { Root, RootContent } from "mdast";
import type { EpicDraft } from "@/app/canonApi.ts";
import { appCopy, getAppLocale, useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store";
import { appShellTheme } from "@/app/utils";
import { Button, ButtonContainer, Clickable, Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, IconButton,
  Popover, PopoverAnchor, PopoverContent, PopoverTrigger, ScrollArea, Stack, Trash2, Typo } from "@/butler-ds";
import { parseMarkdown } from "../documents/documentTree";

/** Today: the time of day; else the date. */
export function draftTime(iso: string): string {
  const date = new Date(iso);
  const today = date.toDateString() === new Date().toDateString();
  return new Intl.DateTimeFormat(getAppLocale(), today ? { hour: "numeric", minute: "2-digit" } : { month: "long", day: "numeric" }).format(date);
}

function plainText(node: Root | RootContent): string {
  if (node.type === "text" || node.type === "inlineCode") return node.value;
  return "children" in node ? node.children.map(plainText).join("") : "";
}

/** The text of the first paragraph or code block in reading order. */
function firstText(node: Root | RootContent): string | undefined {
  if (node.type === "paragraph") return plainText(node);
  if (node.type === "code") return node.value;
  if (node.type === "heading" || !("children" in node)) return undefined;
  for (const child of node.children) {
    const text = firstText(child);
    if (text !== undefined) return text;
  }
  return undefined;
}

export function DraftQuestion({ draft, onContinue, onNew, onClose }: {
  draft: EpicDraft; onContinue: () => void; onNew: () => void; onClose: () => void;
}) {
  useAppLocale();
  const copy = appCopy.canon.drafts;
  return <Dialog modal open onOpenChange={value => { if (!value) onClose(); }}>
    <DialogContent role="alertdialog" size="sm" showCloseButton={false}
      onPointerDownOutside={event => event.preventDefault()}>
      <DialogHeader><DialogTitle>{copy.found}</DialogTitle>
        <DialogDescription>{draft.body.title.trim() || copy.untitled} · {draftTime(draft.updated_at)}</DialogDescription></DialogHeader>
      <DialogFooter><ButtonContainer size="sm" justify="end">
        <Button size="sm" variant="ghost" onClick={onNew}>{copy.startNew}</Button>
        <Button size="sm" onClick={onContinue}>{copy.resume}</Button>
      </ButtonContainer></DialogFooter>
    </DialogContent>
  </Dialog>;
}

/** The count button and its list. `children` draws the footer around the button. */
export function DraftList({ drafts, onSelect, onRemove, compact, disabled, children }: {
  disabled: boolean; drafts: EpicDraft[]; onSelect: (draft: EpicDraft) => void; onRemove: (id: string) => void;
  /** The list is then as wide as the footer, so never wider than the dialog. */
  compact: boolean; children: (button: ReactNode) => ReactElement;
}) {
  useAppLocale();
  const copy = appCopy.canon.drafts;
  const [open, setOpen] = useState(false);
  const settings = useButlerStore(state => state.settings);
  if (disabled && open) setOpen(false);
  const footer = children(drafts.length
    ? <PopoverTrigger asChild><Button type="button" size="sm" variant="ghost" disabled={disabled}>{copy.count(drafts.length)}</Button></PopoverTrigger>
    : null);
  return <Popover open={open && drafts.length > 0} onOpenChange={setOpen}>
    {compact ? <PopoverAnchor asChild>{footer}</PopoverAnchor> : footer}
    <PopoverContent side="top" align="end" density="list" width={compact ? "anchor" : "default"} theme={appShellTheme(settings)}>
      <ScrollArea maxHeight="sm">
        <Stack gap="xs">
          {drafts.map(draft => <Stack key={draft.id} align="row" cross="center" gap="xs" wrap={false}>
            <Stack.Item grow basis="0" minWidth="0">
              <Clickable stretch onClick={() => { setOpen(false); onSelect(draft); }}>
                <Stack gap="none" grow basis="0" minWidth="0">
                  <Typo.Text truncate>{draft.body.title.trim() || copy.untitled}</Typo.Text>
                  <Typo.Caption tone="secondary" truncate>{[draftTime(draft.updated_at), firstText(parseMarkdown(draft.body.description))].filter(Boolean).join(" · ")}</Typo.Caption>
                </Stack>
              </Clickable>
            </Stack.Item>
            <IconButton label={copy.remove} onClick={() => onRemove(draft.id)}><Trash2 size="sm" /></IconButton>
          </Stack>)}
        </Stack>
      </ScrollArea>
    </PopoverContent>
  </Popover>;
}
