import { create } from "zustand";
import { api, apiErrorCode } from "./api";
import type { TimelineEvent } from "./types";
import type { Computer, ComputerConnection, MainModelKind } from "../components/settings/computerTypes";

export type { ComputerConnection } from "../components/settings/computerTypes";

/** Relay state seeded by the connection route and updated by live events. */
export const useComputerConnections = create<{ states: Record<string, ComputerConnection> }>(() => ({ states: {} }));

export const useComputerChanges = create<{ revision: number; signIn: Computer | null; setup: Computer | null }>(() => ({ revision: 0, signIn: null, setup: null }));

export function setComputerConnection(id: string, state: ComputerConnection) {
  useComputerConnections.setState(({ states }) => ({ states: { ...states, [id]: state } }));
}

/** Connection failures only the user can fix. The gateway's live relay (`live_pump.rs`) stops at them too, except `project_folder_unsafe`: a corrected folder does not wake it. */
const COMPUTER_NEEDS_USER = new Set([
  "host_key_changed", "ssh_auth_failed", "ssh_client_missing",
  "remote_key_mismatch", "computer_not_found", "unsupported_computer",
  "checksum_mismatch", "project_folder_unsafe",
]);

export function computerNeedsUser(error: unknown): boolean {
  return COMPUTER_NEEDS_USER.has(apiErrorCode(error) ?? "");
}

export function markComputerUnreachable(id: string | undefined, error: unknown) {
  const code = apiErrorCode(error);
  if (id && (code === "remote_unavailable" || code === "remote_request_failed" || code === "ssh_unreachable" || computerNeedsUser(error))) {
    setComputerConnection(id, "unreachable");
  }
}

/** A loaded session view proves the computer answers again. */
export function markComputerReached(id: string | undefined) {
  if (id && useComputerConnections.getState().states[id] === "unreachable") setComputerConnection(id, "connected");
}

export function publishComputerEvent(event: TimelineEvent, { refreshNavigation, recent, openSettings }: {
  refreshNavigation(): void;
  recent: boolean;
  openSettings(section: string): Promise<boolean>;
}) {
  if (event.type === "computers.changed") {
    refreshNavigation();
    useComputerChanges.setState(({ revision }) => ({ revision: revision + 1 }));
    const payload = event.payload as { computer_id?: unknown; sign_in?: unknown } | undefined;
    if (recent && payload?.sign_in === true && typeof payload.computer_id === "string") {
      void openComputerSignIn(payload.computer_id, openSettings);
    }
  }
  if (event.type !== "remote.connection_changed") return;
  const payload = event.payload as { computer_id?: unknown; state?: unknown } | undefined;
  if (typeof payload?.computer_id === "string" && typeof payload.state === "string") {
    setComputerConnection(payload.computer_id, payload.state as ComputerConnection);
  }
}

export function listComputers(): Promise<{ computers: Computer[]; main_model: MainModelKind }> {
  return api("/computers");
}

async function openComputerSignIn(id: string, openSettings: (section: string) => Promise<boolean>) {
  const result = await listComputers().catch(() => undefined);
  const computer = result?.computers.find((entry) => entry.id === id);
  if (!computer) return;
  useComputerChanges.setState({ signIn: computer });
  if (!await openSettings("computers")) useComputerChanges.setState({ signIn: null });
}
