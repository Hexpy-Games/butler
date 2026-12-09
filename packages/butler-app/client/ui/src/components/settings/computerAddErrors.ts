import { appCopy } from "@/app/copy.ts";
import type { HostTarget } from "./computersApi";

export type ComputerField = "name" | "address" | "port" | "keyFile" | "password" | "folder" | "environment" | "environmentText";
export interface ComputerFieldError { field: ComputerField; message: string }
export interface ComputerForm {
  name: string;
  address: string;
  auth: "password" | "keyFile";
  password: string;
  port: string;
  keyFile: string;
  folder: string;
  environmentText: string;
}

export const EMPTY_COMPUTER_FORM: ComputerForm = { name: "", address: "", auth: "password", password: "", port: "", keyFile: "", folder: "", environmentText: "" };

export const COMPUTER_FIELD_IDS: Record<ComputerField, string> = {
  name: "computer-name",
  address: "computer-address",
  port: "computer-port",
  keyFile: "computer-key-file",
  password: "computer-password",
  folder: "computer-folder",
  environment: "computer-environment",
  environmentText: "computer-environment-text",
};

export function addFailure(code: string | undefined, line?: number): ComputerFieldError | null {
  const copy = appCopy.computers.errors;
  if (line !== undefined) {
    const messages = new Map([
      ["computer_env_line_invalid", copy.environment.lineInvalid],
      ["computer_env_name_reserved", copy.environment.lineReserved],
      ["computer_env_name_duplicate", copy.environment.lineDuplicate],
      ["computer_env_name_secret", copy.environment.lineSecret],
    ]);
    const message = code === undefined ? undefined : messages.get(code);
    return message ? { field: "environmentText", message: message(line) } : null;
  }
  const fields = new Map<string, ComputerFieldError>([
    ["ssh_auth_failed", { field: "address", message: copy.keyLogin }],
    ["ssh_password_wrong", { field: "password", message: copy.passwordWrong }],
    ["ssh_password_not_allowed", { field: "password", message: copy.passwordNotAllowed }],
    ["ssh_password_extra_step", { field: "password", message: copy.passwordExtraStep }],
    ["computer_password_invalid", { field: "password", message: copy.passwordInvalid }],
    ["ssh_key_install_failed", { field: "address", message: copy.keyInstallFailed }],
    ["ssh_unreachable", { field: "address", message: copy.unreachable }],
    ["ssh_client_missing", { field: "address", message: copy.unreachable }],
    ["host_key_changed", { field: "address", message: copy.fingerprintChanged }],
    ["computer_host_different", { field: "address", message: copy.otherComputer }],
    ["unsupported_computer", { field: "address", message: copy.unsupported }],
    ["computer_address_invalid", { field: "address", message: copy.addressInvalid }],
    ["computer_name_taken", { field: "name", message: copy.nameTaken }],
    ["computer_name_required", { field: "name", message: copy.nameInvalid }],
    ["computer_name_invalid", { field: "name", message: copy.nameInvalid }],
    ["computer_port_invalid", { field: "port", message: copy.portInvalid }],
    ["computer_key_file_invalid", { field: "keyFile", message: copy.keyFileInvalid }],
    ["computer_folder_unavailable", { field: "folder", message: copy.folderInvalid }],
    ["computer_folder_required", { field: "folder", message: copy.folderInvalid }],
    ["project_folder_unsafe", { field: "folder", message: copy.homeFolder }],
    ["computer_env_name_invalid", { field: "environment", message: copy.environment.nameInvalid }],
    ["computer_env_name_reserved", { field: "environment", message: copy.environment.reserved }],
    ["computer_env_name_duplicate", { field: "environment", message: copy.environment.duplicate }],
    ["computer_env_value_required", { field: "environment", message: copy.environment.valueRequired }],
    ["computer_env_value_invalid", { field: "environment", message: copy.environment.valueInvalid }],
    ["computer_env_too_many", { field: "environment", message: copy.environment.tooMany }],
    ["computer_env_too_large", { field: "environment", message: copy.environment.tooLarge }],
    ["computer_env_store_unavailable", { field: "environment", message: copy.environment.storeUnavailable }],
  ]);
  return code === undefined ? null : fields.get(code) ?? null;
}

export function validateComputerForm(form: ComputerForm): ComputerFieldError | null {
  const port = form.port.trim();
  if (port && (!/^\d{1,5}$/u.test(port) || Number(port) < 1 || Number(port) > 65535)) {
    return { field: "port", message: appCopy.computers.errors.portInvalid };
  }
  const folder = form.folder.trim();
  if (folder === "~" || folder === "~/") return { field: "folder", message: appCopy.computers.errors.homeFolder };
  return null;
}

export function hostTarget(form: ComputerForm): HostTarget {
  return {
    address: form.address.trim(),
    port: form.port.trim() ? Number(form.port.trim()) : undefined,
    key_file: form.auth === "keyFile" ? form.keyFile.trim() || undefined : undefined,
  };
}
