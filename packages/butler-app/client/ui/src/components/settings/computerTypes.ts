export type ComputerModelSource = "follow" | "chatgpt" | "none" | { key: string };
export type MainModelKind = "key" | "chatgpt" | "none";

export interface ComputerModelOption {
  model_ref: string;
  display_name: string;
  auth_type: "api_key" | "chatgpt_oauth";
}

export interface Computer {
  id: string;
  name: string;
  address: string;
  port: number | null;
  key_file: string | null;
  managed_key?: boolean;
  folder: string;
  os: string;
  arch: string;
  glibc: string | null;
  stops_on_logout: boolean;
  ai_connected: boolean;
  model_source: ComputerModelSource;
  default_model?: string | null;
  applied_model?: string | null;
  model_state?: "ready" | "chatgpt_sign_in" | "needed";
  models?: ComputerModelOption[];
  chatgpt_signed_in?: boolean;
  environment: string[];
  environment_text: string;
  added_at: string;
}

export type ComputerConnection = "idle" | "connecting" | "connected" | "reconnecting" | "unreachable";
