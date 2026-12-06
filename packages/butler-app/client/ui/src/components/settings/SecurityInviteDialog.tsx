import { useEffect, useRef, useState } from "react";
import { appCopy } from "@/app/copy.ts";
import {
  Button, ButtonContainer, CopyButton, Dialog, DialogContent, DialogForm, QrCode,
  SegmentedControl, SettingsField, Spinner, Stack, Typo,
} from "@/butler-ds";
import type { CreatedInvite } from "./securityApi";
import { inviteDate } from "./SecurityInvitesSection";
import type { usePairingInvites } from "./usePairingInvites";

export function SecurityInviteDialog({ open, onOpenChange, invites }: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  invites: ReturnType<typeof usePairingInvites>;
}) {
  const copy = appCopy.settings.security;
  const [uses, setUses] = useState("1");
  const [days, setDays] = useState("7");
  const [created, setCreated] = useState<CreatedInvite | null>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const trigger = useRef<HTMLElement>(null);
  const revision = useRef(0);
  const { busy } = invites;

  useEffect(() => {
    if (!open) return;
    setUses("1");
    setDays("7");
    setCreated(null);
  }, [open]);

  useEffect(() => { if (created) closeButton.current?.focus(); }, [created]);

  function changeOpen(next: boolean) {
    if (!next) {
      revision.current++;
      setCreated(null);
    }
    onOpenChange(next);
  }

  async function submit() {
    if (busy || created) return;
    const request = revision.current;
    const result = await invites.create(Number(uses), Number(days));
    if (request === revision.current) setCreated(result);
  }

  return (
    <Dialog open={open} onOpenChange={changeOpen}>
      <DialogContent closeLabel={appCopy.common.close} size="sm" showCloseButton={!created && !busy}
        onOpenAutoFocus={() => {
          trigger.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        }}
        onCloseAutoFocus={(event) => { event.preventDefault(); trigger.current?.focus(); }}
        onKeyDown={(event) => {
          if (event.key === "Enter" && event.target instanceof HTMLElement && event.target.role === "radio") {
            event.preventDefault();
            void submit();
          }
        }}>
        <DialogForm dialog title={copy.createInvite} busy={busy} onSubmit={() => void submit()}
          footer={<ButtonContainer size="default" justify="end">
            {created ? (
              <Button type="button" ref={closeButton} onClick={() => changeOpen(false)}>{appCopy.common.close}</Button>
            ) : <>
              <Button type="button" variant="outline" disabled={busy} onClick={() => changeOpen(false)}>{appCopy.common.cancel}</Button>
              <Button type="submit" disabled={busy} iconStart={busy ? <Spinner size={14} /> : undefined}>{appCopy.common.create}</Button>
            </>}
          </ButtonContainer>}>
          {created ? <InviteCreated invite={created} /> : <>
            <SettingsField label={copy.inviteUses}
              control={<SegmentedControl ariaLabel={copy.inviteUses} value={uses}
                options={[1, 5, 20].map(n => ({ value: String(n), label: copy.inviteUsesOption(n) }))}
                onValueChange={setUses} />} />
            <SettingsField label={copy.inviteDays}
              control={<SegmentedControl ariaLabel={copy.inviteDays} value={days}
                options={[1, 7, 30].map(n => ({ value: String(n), label: copy.inviteDaysOption(n) }))}
                onValueChange={setDays} />} />
          </>}
        </DialogForm>
      </DialogContent>
    </Dialog>
  );
}

function InviteCreated({ invite }: { invite: CreatedInvite }) {
  const copy = appCopy.settings.security;
  return (
    <Stack align="row" gap="lg" cross="center" wrap>
      {invite.link && <QrCode value={invite.link} label={copy.pairingQr} data-test-class="invite-qr" data-pairing-link={invite.link} />}
      <Stack gap="xs" minWidth="0">
        <Stack align="row" gap="xs" cross="center" wrap>
          <Typo.MetricValue numeric="tabular" wrap="nowrap" data-test-class="invite-code">
            {invite.code.slice(0, 4)} {invite.code.slice(4, 8)} {invite.code.slice(8)}
          </Typo.MetricValue>
          <CopyButton text={invite.code} label={copy.copyInvite} copiedLabel={copy.copied} />
        </Stack>
        <Typo.Caption tone="secondary">{copy.inviteUsesLeft(invite.uses_left)} · {copy.inviteExpires(inviteDate(invite.expires_at))}</Typo.Caption>
        <Typo.Caption tone="secondary">{copy.scanWithPhone}</Typo.Caption>
      </Stack>
    </Stack>
  );
}
