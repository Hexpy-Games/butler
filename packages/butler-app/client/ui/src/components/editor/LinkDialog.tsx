import { useId, useState } from "react";
import { $createTextNode, $getSelection, $insertNodes, $isRangeSelection, $setSelection, type LexicalEditor, type RangeSelection } from "lexical";
import { $createLinkNode, $isLinkNode, TOGGLE_LINK_COMMAND } from "@lexical/link";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { Button, ButtonContainer, Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle, Field, FieldLabel, Input } from "@/butler-ds";
import { $ensureSelection } from "./editorBlocks.ts";

/** The selection when the dialog opens, and the URL of the link it is in. */
function readSelection(editor: LexicalEditor): { selection: RangeSelection | null; url: string | null } {
  return editor.getEditorState().read(() => {
    const selection = $getSelection();
    if (!$isRangeSelection(selection)) return { selection: null, url: null };
    const node = selection.anchor.getNode(), parent = node.getParent();
    const link = $isLinkNode(node) ? node : $isLinkNode(parent) ? parent : null;
    return { selection: selection.clone(), url: link?.getURL() ?? null };
  });
}

/** Callers mount on open. */
export function LinkDialog({ editor, onClose }: { editor: LexicalEditor; onClose: () => void }) {
  useAppLocale();
  const copy = appCopy.canon.editor;
  const id = useId();
  const [{ selection, url: linkUrl }] = useState(() => readSelection(editor));
  const linked = linkUrl !== null;
  const [address, setAddress] = useState(linkUrl ?? "");
  const write = (change: (selection: RangeSelection) => void) => {
    editor.update(() => {
      if (selection) $setSelection(selection.clone());
      else $ensureSelection();
      const current = $getSelection();
      if ($isRangeSelection(current)) change(current);
    });
    onClose();
  };
  const apply = () => {
    const typed = address.trim();
    if (!typed) return;
    const url = /^(?:[a-z][a-z0-9+.-]*:\/\/|(?:mailto|tel|attachment):)/iu.test(typed) ? typed : `https://${typed}`;
    write(restored => {
      if (restored.isCollapsed() && !linked) $insertNodes([$createLinkNode(url).append($createTextNode(typed))]);
      else editor.dispatchCommand(TOGGLE_LINK_COMMAND, url);
    });
  };
  return <Dialog open onOpenChange={open => { if (!open) onClose(); }}>
    <DialogContent size="sm" closeLabel={appCopy.canon.close} aria-describedby={undefined}
      onCloseAutoFocus={event => { event.preventDefault(); editor.focus(); }}>
      <DialogHeader><DialogTitle>{copy.link}</DialogTitle></DialogHeader>
      <Field><FieldLabel htmlFor={id}>{copy.linkAddress}</FieldLabel>
        <Input id={id} autoFocus inputMode="url" value={address} onChange={event => setAddress(event.target.value)}
          onKeyDown={event => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
            event.preventDefault();
            apply();
          }} /></Field>
      <DialogFooter><ButtonContainer size="sm" justify="end">
        {linked ? <Button size="sm" variant="ghost" type="button" onClick={() => write(() => editor.dispatchCommand(TOGGLE_LINK_COMMAND, null))}>{copy.linkRemove}</Button> : null}
        <Button size="sm" type="button" disabled={!address.trim()} onClick={apply}>{copy.linkApply}</Button>
      </ButtonContainer></DialogFooter>
    </DialogContent>
  </Dialog>;
}
