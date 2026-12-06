import { api, apiErrorCode } from "@/app/api.ts";
import type { SecurityView } from "@/app/types.ts";

export const setTunnel = (enabled: boolean) =>
  api<SecurityView["tunnel"]>("/security/tunnel", { method: "PUT", body: JSON.stringify({ enabled }) });

export function getSecurity(): Promise<SecurityView> {
  return api<SecurityView>("/security");
}

/** Rebinds at once, with no restart. */
export async function setRemoteAccess(enabled: boolean): Promise<void> {
  await updateSecurity({ remote_access_enabled: enabled });
}

/** Replaces the whole list. */
export async function setAllowedHosts(hosts: string[]): Promise<void> {
  await updateSecurity({ allowed_hosts: hosts });
}

export async function setContentHosts(hosts: string[]): Promise<void> { await updateSecurity({ content_hosts: hosts }); }

async function updateSecurity(security: { remote_access_enabled?: boolean; allowed_hosts?: string[]; content_hosts?: string[] }): Promise<void> {
  await api("/settings", { method: "PATCH", body: JSON.stringify({ security }) });
}

/** All timestamps are Unix seconds; status reads never return a code. */
export interface PairingCode {
  id: string;
  code: string;
  expires_at: number;
  expires_in: number;
}
export interface PairingStatus extends Omit<PairingCode, "code"> {
  status: "active" | "pending" | "approved" | "paired" | "rejected" | "expired" | "invalidated";
  request: { device_name: string; platform: string; choices: string[] } | null;
  invalidated_by: string | null;
  device_id: string | null;
}
export interface PairedDevice {
  kind: "browser" | "ios" | "android";
  id: string;
  name: string;
  ip: string;
  created_at: number;
  last_seen_at: number;
}
export const issuePairingCode = () => api<PairingCode>("/security/pairing", { method: "POST" });
export const getPairingStatus = () => api<PairingStatus | null>("/security/pairing");
export const decidePairing = (id: string, pick: string | null) => api<PairingStatus>("/security/pairing/decision", { method: "POST", body: JSON.stringify({ id, pick }) });
export const listPairedDevices = () => api<PairedDevice[]>("/security/devices");
export const revokePairedDevice = (deviceId?: string) => api(
  deviceId ? `/security/devices/${encodeURIComponent(deviceId)}` : "/security/devices",
  { method: "DELETE" },
);

/** The gateway answers security calls only to clients on this computer. */
export function isHostOnlyError(error: unknown): boolean {
  return apiErrorCode(error) === "loopback_required";
}

/** On this computer, but main sent no valid admin credential (missing or unreadable file). */
export function isAdminRequiredError(error: unknown): boolean {
  return apiErrorCode(error) === "admin_credential_required";
}

/** Public credential inventory; tokens and internal account identifiers stay in the agent. */
export interface OauthCredential {
  id: string;
  provider: "chatgpt";
  kind: "sign_in" | "legacy_sign_in";
  label: string | null;
  obtained_at: number | null;
  expires_at: number | null;
  revocable: boolean;
}
export const listOauthCredentials = () => api<{ credentials: OauthCredential[] }>("/security/oauth");
export const removeOauthCredential = (id: string) => api<{ removed: boolean; revoked: boolean | null }>(
  `/security/oauth/${encodeURIComponent(id)}`, { method: "DELETE" },
);

export interface PairingInvite { id: string; uses_left: number; expires_at: number; created_at: number }
export interface CreatedInvite extends PairingInvite { code: string; addresses: string[]; link: string | null }
export const createInvite = (uses: number, days: number) => api<CreatedInvite>("/security/invites", { method: "POST", body: JSON.stringify({ uses, days }) });
export const listInvites = () => api<PairingInvite[]>("/security/invites");
export const revokeInvite = (id: string) => api<{ revoked: true }>(`/security/invites/${encodeURIComponent(id)}`, { method: "DELETE" });
