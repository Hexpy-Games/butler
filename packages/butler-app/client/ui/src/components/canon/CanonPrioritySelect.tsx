import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuRadioGroup, DropdownMenuRadioItem,
  DropdownMenuSeparator, DropdownMenuTrigger, SelectButton, SlidersHorizontal,
} from "@/butler-ds";
import { CanonPriorityDialog } from "./CanonPriorityDialog.tsx";
import { CanonPriorityTag } from "./CanonPriorityTag.tsx";
import { useCanonPriorities } from "./useCanonPriorities.ts";

export function CanonPrioritySelect({ projectId, value, disabled, onChange }: {
  projectId: string; value: number | null; disabled: boolean; onChange: (value: number | null) => void;
}) {
  useAppLocale();
  const copy = appCopy.canon.priority;
  const { priorities, refresh } = useCanonPriorities(projectId);
  const [settings, setSettings] = useState(false);
  const name = priorities?.levels.find(item => item.level === value)?.name;
  const label = value === null ? appCopy.canon.none : name ? `P${value} ${name}` : `P${value}`;
  return <>
    <DropdownMenu>
      <DropdownMenuTrigger asChild><SelectButton size="sm" aria-label={`${copy.label}, ${label}`} disabled={disabled}>
        {label}
      </SelectButton></DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuRadioGroup value={value === null ? "" : String(value)} onValueChange={next => {
          const level = next === "" ? null : Number(next);
          if (level !== value) onChange(level);
        }}>
          {priorities?.levels.map(item => <DropdownMenuRadioItem key={item.level} value={String(item.level)}>
            <CanonPriorityTag level={item.level} />{item.name}
          </DropdownMenuRadioItem>)}
          <DropdownMenuRadioItem value="">{appCopy.canon.none}</DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem disabled={!priorities} onSelect={() => setSettings(true)}><SlidersHorizontal size="sm" />{copy.settings}</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
    {settings && priorities && <CanonPriorityDialog priorities={priorities} onClose={() => setSettings(false)} onRefresh={refresh} />}
  </>;
}
