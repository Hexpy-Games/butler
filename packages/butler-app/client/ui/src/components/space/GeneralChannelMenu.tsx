import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { useComposerStore } from "../conversation/composerStore";
import type { SpaceRowData } from "@/app/space/projection";
import {
  Archive, DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger,
  IconButton, IconSlot, MessageSquarePlus, MoreHorizontal,
} from "@/butler-ds";
import { ClearGeneralDialog } from "./ClearGeneralDialog";

export function GeneralChannelMenu({ row, open, onOpenChange }: {
  row: SpaceRowData; open: boolean; onOpenChange(open: boolean): void;
}) {
  useAppLocale();
  const [confirm, setConfirm] = useState(false);
  return <>
    <DropdownMenu open={open} onOpenChange={onOpenChange}>
      <DropdownMenuTrigger asChild>
        <IconButton label={appCopy.space.rowMenu(row.title)} selected={open}><MoreHorizontal size="sm" /></IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" sideOffset={8}>
        <DropdownMenuItem onSelect={() => useComposerStore.getState().insertSessionReference?.({ sessionId: "general", titleSnapshot: row.title })}>
          <IconSlot size="sm"><MessageSquarePlus /></IconSlot>{appCopy.space.reference}
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={() => setConfirm(true)}>
          <IconSlot size="sm"><Archive /></IconSlot>{appCopy.clearChat.title}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
    <ClearGeneralDialog open={confirm} onOpenChange={setConfirm} />
  </>;
}
