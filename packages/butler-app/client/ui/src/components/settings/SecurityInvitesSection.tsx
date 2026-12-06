import { appCopy, getAppLocale } from "@/app/copy.ts";
import { Button, ListRow, SettingsSection, Smartphone, Stack, Tooltip } from "@/butler-ds";
import type { usePairingInvites } from "./usePairingInvites";

export function inviteDate(expiresAt: number): string {
  return new Intl.DateTimeFormat(getAppLocale(), { month: "long", day: "numeric" }).format(expiresAt * 1000);
}

export function securityInvitesSection({ disabled, invites }: {
  disabled: boolean;
  invites: ReturnType<typeof usePairingInvites>;
}) {
  if (invites.state === "loading" || (invites.state === "ready" && !invites.invites.length)) return null;
  const copy = appCopy.settings.security;
  const unavailable = disabled || invites.busy;
  return (
    <SettingsSection id="pairing-invites" kind="list" title={copy.invites}
      state={invites.state} onRetry={() => void invites.refresh()}>
      {invites.invites.map((invite) => {
        const date = inviteDate(invite.expires_at);
        return (
          <Stack key={invite.id} align="row" cross="center" gap="sm" wrap data-test-class="invite-row">
            <Stack grow minWidth="0">
              <ListRow icon={<Smartphone size="md" />} title={copy.inviteUsesLeft(invite.uses_left)}
                meta={copy.inviteExpires(date)} />
            </Stack>
            <Tooltip label={unavailable ? copy.working : copy.revokeInvite(date)}>
              <Button size="sm" variant="outline" disabled={unavailable}
                aria-label={copy.revokeInvite(date)} onClick={() => void invites.revoke(invite.id)}>
                {appCopy.common.cancel}
              </Button>
            </Tooltip>
          </Stack>
        );
      })}
    </SettingsSection>
  );
}
