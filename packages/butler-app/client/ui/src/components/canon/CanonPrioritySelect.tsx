import { useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import { appShellTheme } from "@/app/utils.ts";
import { OptionMenu, OptionMenuItem, Popover, PopoverContent, PopoverTrigger, SelectButton, Separator, SlidersHorizontal, Stack } from "@/butler-ds";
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
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const appSettings = useButlerStore(store => store.settings);
  const name = priorities?.levels.find(item => item.level === value)?.name;
  const label = value === null ? appCopy.canon.none : name ? `P${value} ${name}` : `P${value}`;
  const choose = (next: number | null) => {
    if (next !== value) onChange(next);
    setOpen(false);
  };
  return <>
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild><SelectButton ref={trigger} size="sm" aria-label={`${copy.label}, ${label}`} disabled={disabled}>
        {label}
      </SelectButton></PopoverTrigger>
      <PopoverContent align="end" theme={appShellTheme(appSettings)} data-menu-size="content" sideOffset={6}
        onOpenAutoFocus={event => {
          event.preventDefault();
          const menu = event.currentTarget as HTMLElement;
          (menu.querySelector<HTMLButtonElement>('[data-slot="option-menu-item"][aria-current="true"]')
            ?? menu.querySelector<HTMLButtonElement>('[data-slot="option-menu-item"]:not(:disabled)'))?.focus();
        }}
        onCloseAutoFocus={event => {
          event.preventDefault();
          if (!settings && document.activeElement === document.body) trigger.current?.focus();
        }}>
        <OptionMenu title={copy.label} size="fit">
          {priorities?.levels.map(item => <OptionMenuItem key={item.level} selected={item.level === value}
            label={<Stack inline align="row" cross="center" gap="xs"><CanonPriorityTag level={item.level} />{item.name}</Stack>}
            onClick={() => choose(item.level)} />)}
          <OptionMenuItem selected={value === null} label={appCopy.canon.none} onClick={() => choose(null)} />
          <Separator />
          <OptionMenuItem icon={<SlidersHorizontal size="sm" />} label={copy.settings} disabled={!priorities}
            onClick={() => { setOpen(false); setSettings(true); }} />
        </OptionMenu>
      </PopoverContent>
    </Popover>
    {settings && priorities && <CanonPriorityDialog priorities={priorities} onClose={() => setSettings(false)} onRefresh={refresh}
      returnFocus={() => trigger.current?.focus()} />}
  </>;
}
