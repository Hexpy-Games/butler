import { appCopy, useAppLocale } from "@/app/copy";
import { useComputerConnections } from "@/app/computerEvents";
import { ComposerSelectControl, Monitor, Select, SelectContent, SelectItem, SelectValue } from "@/butler-ds";
import { computerStatus, modelNotice } from "@/components/settings/hooks/useComputers";
import { useComposerStore } from "./composerStore";
import type { useComposerComputers } from "./hooks/useComposerComputers";

export function ComposerLocationSelect({ computers, selected, notice }: ReturnType<typeof useComposerComputers>) {
  useAppLocale();
  const computerId = useComposerStore((store) => store.computerId);
  const setComputerId = useComposerStore((store) => store.setComputerId);
  const isSending = useComposerStore((store) => store.isSending);
  const states = useComputerConnections((store) => store.states);

  if (!computers.length) return null;
  const copy = appCopy.computers;
  const label = selected ? notice ? `${selected.name} · ${notice}` : selected.name : copy.thisComputer;
  return (
    <Select value={computerId || "local"} disabled={isSending}
      onValueChange={(value) => setComputerId(value === "local" ? "" : value)}>
      <ComposerSelectControl aria-label={copy.location} data-test-class="composer-location-select" icon={<Monitor size="sm" />}>
        <SelectValue>{label}</SelectValue>
      </ComposerSelectControl>
      <SelectContent position="popper" side="top">
        <SelectItem value="local">{copy.thisComputer}</SelectItem>
        {computers.map((computer) => {
          const status = computerStatus(states[computer.id] ?? "idle");
          const disabled = status === "disconnected";
          const detail = modelNotice(computer) ?? (disabled ? copy.status[status] : undefined);
          return <SelectItem key={computer.id} value={computer.id} disabled={disabled}>
            {detail ? `${computer.name} · ${detail}` : computer.name}
          </SelectItem>;
        })}
      </SelectContent>
    </Select>
  );
}
