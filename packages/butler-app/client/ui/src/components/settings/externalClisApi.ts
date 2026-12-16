import { api } from "@/app/api.ts";

export type ExternalCliStatus =
  | "ready"
  | "signed_out"
  | "update_required"
  | "not_installed"
  | "unknown";

export interface ExternalCliLogin {
  status: "pending" | "failed";
  auth_url: string | null;
}

export interface ExternalCli {
  id: string;
  label: string;
  status: ExternalCliStatus;
  version: string | null;
  min_version: string;
  can_sign_in: boolean;
  login: ExternalCliLogin | null;
}

export interface ExternalClisView {
  clis: ExternalCli[];
}

export function getExternalClis(): Promise<ExternalClisView> {
  return api<ExternalClisView>("/setup/external-clis");
}

export function refreshExternalClis(): Promise<ExternalClisView> {
  return api<ExternalClisView>("/setup/external-clis/refresh", { method: "POST" });
}

export function startClaudeLogin(): Promise<ExternalClisView> {
  return api<ExternalClisView>("/setup/external-clis/claude-subscription/login", { method: "POST" });
}

export function cancelClaudeLogin(): Promise<ExternalClisView> {
  return api<ExternalClisView>("/setup/external-clis/claude-subscription/login/cancel", { method: "POST" });
}
