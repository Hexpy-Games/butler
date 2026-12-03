import { useState } from "react";
import type { ShareAccess } from "@/app/publishing";
import { appCopy } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { appShellTheme } from "@/app/utils";
import { Link, Lock, OptionMenu, OptionMenuItem, Popover, PopoverContent, PopoverTrigger, SelectButton, Stack, Typo } from "@/butler-ds";

/** Who can open the item. */
export function ShareAccessSelect({ value, disabled, onChange }: { value: ShareAccess; disabled: boolean; onChange: (value: ShareAccess) => void }) {
  const [open, setOpen] = useState(false);
  const settings = useButlerStore((store) => store.settings);
  const copy = appCopy.publishing;
  const options = [
    { id: "owner" as const, icon: <Lock size="md" />, label: copy.shareOnlyMe, description: copy.shareOnlyMeHint },
    { id: "link" as const, icon: <Link size="md" />, label: copy.shareWithLink, description: copy.publicHint },
  ];
  const label = value === "link" ? copy.shareWithLink : copy.shareOnlyMe;
  return <Stack align="row" cross="center" gap="md" wrap={false}>
    <Typo.Text wrap="nowrap">{copy.shareAccess}</Typo.Text>
    <Stack grow minWidth="0">
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger asChild><SelectButton size="sm" disabled={disabled} aria-label={`${copy.shareAccess}, ${label}`}>{label}</SelectButton></PopoverTrigger>
        <PopoverContent align="end" theme={appShellTheme(settings)} data-menu-size="compact" sideOffset={6}>
          <OptionMenu title={copy.shareAccess}>
            {options.map((option) => <OptionMenuItem key={option.id} selected={option.id === value} icon={option.icon} label={option.label}
              description={option.description} descriptionPlacement="block" onClick={() => { onChange(option.id); setOpen(false); }} />)}
          </OptionMenu>
        </PopoverContent>
      </Popover>
    </Stack>
  </Stack>;
}
