import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { EpicCard } from "@/app/canonApi.ts";
import { NavRowSwap, OverflowActionMenu } from "@/butler-ds";
import { SpaceActivity } from "../space/SpaceActivity.tsx";
import { openEpicConversation } from "./canonNavigation.ts";
import { useEpicDelete } from "./useEpicDelete.tsx";

/** The row menu of a 과제 whose conversation is not in the sidebar's list. */
export function CanonEpicMenu({ projectId, epic, locked, running, attention, at, open, onOpenChange }: {
  projectId: string; epic: EpicCard; locked: boolean; running?: boolean; attention?: boolean; at?: string;
  open: boolean; onOpenChange(open: boolean): void;
}) {
  useAppLocale();
  const deletion = useEpicDelete(epic);
  return <NavRowSwap open={open} rest={<SpaceActivity listed running={running} attention={attention} at={at} />}>
    <OverflowActionMenu label={appCopy.space.rowMenu(epic.title)} open={open} onOpenChange={onOpenChange} items={[
      { label: appCopy.canon.openConversation, onSelect: () => void openEpicConversation(projectId, epic) },
      ...(locked || epic.delete_blocked ? [] : [{ label: appCopy.canon.deletion.action, variant: "destructive" as const, onSelect: deletion.request }]),
    ]} />
    {deletion.dialog}
  </NavRowSwap>;
}
