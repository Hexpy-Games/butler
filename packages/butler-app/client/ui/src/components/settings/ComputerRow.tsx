import { appCopy } from "@/app/copy.ts";
import { Button, ButtonContainer, ListRow, Monitor, Stack, Tooltip } from "@/butler-ds";
import type { Computer } from "./computersApi";
import { modelNotice, type ComputerStatus } from "./hooks/useComputers";

export function ComputerRow({ computer, status, busy, onSetup, onEdit, onRemove }: {
  computer: Computer;
  status: ComputerStatus;
  busy: boolean;
  onSetup(): void;
  onEdit(): void;
  onRemove(): void;
}) {
  const copy = appCopy.computers;
  const working = appCopy.settings.security.working;
  const removeLabel = copy.removeComputer(computer.name);
  const description = [computer.address, computer.stops_on_logout ? copy.stopsOnLogout : undefined, modelNotice(computer)]
    .filter(Boolean).join(" · ");
  const setupLabel = computer.model_state === "chatgpt_sign_in" ? copy.setup.signIn
    : computer.model_state === "needed" ? copy.model.title : undefined;
  const remove = (
    <Tooltip label={busy ? working : removeLabel}>
      <Button size="sm" variant="outline" disabled={busy} aria-label={removeLabel} onClick={onRemove}>{copy.remove}</Button>
    </Tooltip>
  );
  const row = (
    <Stack align="row" cross="center" gap="sm" wrap data-test-class="computer-row">
      <Stack grow minWidth="0">
        <ListRow icon={<Monitor size="md" />} title={computer.name} description={description} meta={copy.status[status]} />
      </Stack>
      <ButtonContainer size="sm">
        {setupLabel && (
          <Tooltip label={busy ? working : undefined}>
            <Button size="sm" variant="outline" disabled={busy} onClick={onSetup}>{setupLabel}</Button>
          </Tooltip>
        )}
        <Tooltip label={busy ? working : undefined}>
          <Button size="sm" variant="outline" disabled={busy} onClick={onEdit}>{copy.edit}</Button>
        </Tooltip>
        {remove}
      </ButtonContainer>
    </Stack>
  );
  return computer.stops_on_logout ? <Tooltip label={copy.stopsOnLogoutHint} wrap>{row}</Tooltip> : row;
}
