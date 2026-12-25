import { useState } from "react";
import { FORMAT_TEXT_COMMAND, type LexicalEditor } from "lexical";
import { REMOVE_LIST_COMMAND } from "@lexical/list";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store";
import { appShellTheme } from "@/app/utils";
import { ADAPTIVE_MEDIA, Bold, Button, CheckList, ChevronDown, DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem,
  DropdownMenuTrigger, IconButton, Link, ListBullet, OverflowActionMenu, Paperclip, Stack, Tooltip, useMediaMatch } from "@/butler-ds";
import { $applyBlock, $ensureSelection, BLOCKS, useEditorFormats, type BlockType } from "./editorBlocks.ts";
import { LinkDialog } from "./LinkDialog.tsx";

interface Props {
  /** Null in source mode: the block menu and the format buttons are disabled. */
  editor: LexicalEditor | null;
  source: boolean;
  onSource: (next: boolean) => void;
  attach: { pick: () => void; disabled: boolean; tooltip?: string };
  disabled: boolean;
}

export function EditorToolbar({ editor, source, onSource, attach, disabled }: Props) {
  useAppLocale();
  const copy = appCopy.canon.editor;
  const { block, bold, link } = useEditorFormats(editor);
  const compact = useMediaMatch(ADAPTIVE_MEDIA.compact);
  const [linking, setLinking] = useState(false);
  const off = disabled || !editor;
  // A code block holds plain text.
  const plain = off || block === "code";
  const toggleBold = () => {
    editor?.update($ensureSelection, { discrete: true });
    editor?.dispatchCommand(FORMAT_TEXT_COMMAND, "bold");
    editor?.focus();
  };
  const toggleList = (type: "bullet" | "check") => {
    if (block === type) {
      editor?.update($ensureSelection, { discrete: true });
      editor?.dispatchCommand(REMOVE_LIST_COMMAND, undefined);
    } else editor?.update(() => $applyBlock(editor, type));
    editor?.focus();
  };
  const overflow = [
    ...(compact && !plain ? [{ label: copy.link, onSelect: () => setLinking(true) }] : []),
    { label: source ? copy.rich : copy.source, onSelect: () => onSource(!source) },
  ];
  return <>
    <Stack align="row" cross="center" gap={compact ? "none" : "xs"} wrap={!compact} onMouseDown={event => event.preventDefault()}>
      <BlockMenu editor={editor} block={block} disabled={off} />
      <IconButton label={copy.bold} selected={bold} pressed={bold} disabled={plain} onClick={toggleBold}><Bold size="sm" /></IconButton>
      <IconButton label={copy.bullet} selected={block === "bullet"} pressed={block === "bullet"} disabled={off} onClick={() => toggleList("bullet")}><ListBullet size="sm" /></IconButton>
      <IconButton label={copy.check} selected={block === "check"} pressed={block === "check"} disabled={off} onClick={() => toggleList("check")}><CheckList size="sm" /></IconButton>
      {compact ? null : <IconButton label={copy.link} selected={link} pressed={link} disabled={plain} onClick={() => setLinking(true)}><Link size="sm" /></IconButton>}
      <Tooltip wrap label={attach.tooltip}>
        <IconButton label={appCopy.canon.attachFile} disabled={attach.disabled} onClick={attach.pick}><Paperclip size="sm" /></IconButton>
      </Tooltip>
      <OverflowActionMenu label={copy.more} items={overflow} />
    </Stack>
    {linking && editor ? <LinkDialog editor={editor} onClose={() => setLinking(false)} /> : null}
  </>;
}

function BlockMenu({ editor, block, disabled }: { editor: LexicalEditor | null; block: BlockType; disabled: boolean }) {
  const copy = appCopy.canon.editor;
  const settings = useButlerStore(state => state.settings);
  const current = BLOCKS.find(item => item.type === block) ?? BLOCKS[0];
  return <DropdownMenu>
    <DropdownMenuTrigger asChild>
      <Button type="button" size="sm" variant="ghost" disabled={disabled}>{copy[current.label]}<ChevronDown size="sm" /></Button>
    </DropdownMenuTrigger>
    <DropdownMenuContent theme={appShellTheme(settings)} onCloseAutoFocus={event => { event.preventDefault(); editor?.focus(); }}>
      <DropdownMenuRadioGroup value={block} onValueChange={value => editor?.update(() => $applyBlock(editor, value as BlockType))}>
        {BLOCKS.map(item => <DropdownMenuRadioItem key={item.type} value={item.type}>{copy[item.label]}</DropdownMenuRadioItem>)}
      </DropdownMenuRadioGroup>
    </DropdownMenuContent>
  </DropdownMenu>;
}
