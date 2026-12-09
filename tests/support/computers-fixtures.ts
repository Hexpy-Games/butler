import type { CredentialListView } from "../../packages/butler-app/client/ui/src/app/types.ts";
import type { Computer, ComputerConnection, ComputerModelOption, ComputerModelSource, MainModelKind } from "../../packages/butler-app/client/ui/src/components/settings/computerTypes.ts";

const addedAt = "2026-11-23T00:00:00Z";
const defaults = {
  port: null, key_file: null, folder: "~/projects", os: "linux", arch: "x86_64", glibc: null,
  environment: [], environment_text: "", stops_on_logout: false, ai_connected: true, added_at: addedAt, model_source: "follow" as ComputerModelSource,
};

export const computerFixtures = [
  { ...defaults, id: "10000000-0000-4000-8000-000000000001", name: "Studio iMac", address: "studio" },
  { ...defaults, id: "10000000-0000-4000-8000-000000000002", name: "Living room PC", address: "living-room" },
  { ...defaults, id: "10000000-0000-4000-8000-000000000003", name: "Shared machine", address: "shared", stops_on_logout: true },
] satisfies Computer[];
const states: Record<string, ComputerConnection> = {
  [computerFixtures[0]!.id]: "connected",
  [computerFixtures[1]!.id]: "unreachable",
};
const credentials: CredentialListView = {
  credentials: [
    { id: "openai", provider_id: "openai", auth_type: "api_key", label: "OpenAI", masked_value: "sk-…test",
      created_at: addedAt, updated_at: addedAt, model_refs: [] },
  ],
  store: { backend: "fallback_file", reason: "config", override_ignored: false, legacy_plaintext: 0 },
};

export const computerAuthUrl = "http://127.0.0.1:9/oauth";
type ComputerCall = { method: string; path: string; body: unknown };
type ComputerStep = "host-key" | "add" | "start" | "edit" | "delete";

export function computersFocusResponse(path: string): unknown {
  if (path === "/security") {
    return { remote_access_enabled: false, bind_addresses: ["127.0.0.1:18765"], lan_urls: [], allowed_hosts: [], content_hosts: [] };
  }
  if (path === "/computers") return { computers: computerFixtures, main_model: "key" };
  const id = path.match(/^\/computers\/([^/]+)\/connection$/u)?.[1];
  if (id) return { state: states[id] ?? "idle", error: null };
}

export function createComputersFake() {
  const calls: ComputerCall[] = [];
  const failures = new Map<ComputerStep, { code: string; line?: number }>();
  const fake = {
    calls,
    computers: [] as Computer[],
    mainModel: "key" as MainModelKind,
    holds: {} as Partial<Record<ComputerStep, Promise<void>>>,
    nextModelState: "ready" as NonNullable<Computer["model_state"]>,
    models: [
      { model_ref: "openai/gpt-5.5", display_name: "GPT-5.5", auth_type: "api_key" },
      { model_ref: "anthropic/claude-sonnet-5-5", display_name: "Claude Sonnet 5.5", auth_type: "api_key" },
    ] as ComputerModelOption[],
    oauthStatus: "pending",
    oauthCancelStatus: "cancelled",
    failNext(step: ComputerStep, code: string, line?: number) { failures.set(step, { code, line }); },
    respond,
  };
  const ok = (data: unknown, status = 200) => ({ status, json: { protocol_version: "butler.app.v1", data } });
  const error = (code: string, status = 422, line?: number) => ({ status, json: { error: { code, message: "TEST", line } } });

  async function respond(call: ComputerCall) {
    calls.push(call);
    const { method, body } = call;
    const [path = "", search] = call.path.split("?", 2);
    const [, id, action] = path.match(/^\/computers\/([^/]+)(?:\/(.*))?$/u) ?? [];
    const step = method === "PUT" && id && !action ? "edit"
      : method === "DELETE" && id && !action ? "delete"
      : method !== "POST" ? undefined : path === "/computers/host-key" ? "host-key"
      : path === "/computers" ? "add" : /^\/computers\/[^/]+\/start$/u.test(path) ? "start" : undefined;
    if (step) await fake.holds[step];
    const failure = step && failures.get(step);
    if (step && failure) {
      failures.delete(step);
      const { code, line } = failure;
      return error(code, step === "delete" ? 409 : code.startsWith("computer_env_") ? 400 : 422, line);
    }
    if (path === "/credentials" && method === "GET") return ok(credentials);
    if (path === "/computers" && method === "GET") return ok({ computers: fake.computers, main_model: fake.mainModel });
    if (step === "host-key") return ok({ trusted: true });
    if (step === "add") {
      const { name, address, port, key_file, folder, model_source, environment_text } = body as Pick<Computer, "name" | "address" | "port" | "key_file" | "folder" | "model_source" | "environment_text">;
      const computer = { ...defaults, id: crypto.randomUUID(), environment_text: environment_text ?? "", environment: ["API_TOKEN"], name, address, folder, port: port ?? null, key_file: key_file ?? null, ai_connected: false, model_source };
      fake.computers.push(computer);
      return ok({ computer }, 201);
    }
    const computer = fake.computers.find((entry) => entry.id === id);
    if (!computer) return error("computer_not_found");
    if (step === "edit") {
      const environment = (body as { environment?: { name: string }[] }).environment?.map(({ name }) => name).sort();
      const { name, address, port, key_file, folder, model_source, environment_text } = body as Pick<Computer, "name" | "address" | "port" | "key_file" | "folder" | "model_source" | "environment_text">;
      const { default_model } = body as Pick<Computer, "default_model">;
      const edited = {
        ...computer, environment: environment ?? computer.environment, environment_text: environment_text ?? computer.environment_text, name, address, folder, port: port ?? null, key_file: key_file ?? null, model_source,
        ...(default_model ? { default_model, applied_model: default_model, model_state: "ready" as const } : {}),
        ai_connected: model_source !== "none" && model_source !== "chatgpt",
      };
      fake.computers = fake.computers.map((entry) => entry.id === id ? edited : entry);
      return ok({ computer: edited });
    }
    if (method === "DELETE" && !action) {
      fake.computers = fake.computers.filter((entry) => entry.id !== id);
      return ok({ deleted: true, remote_cleaned: new URLSearchParams(search).get("force") !== "true" });
    }
    if (step === "start") {
      computer.ai_connected = computer.model_source !== "none" && computer.model_source !== "chatgpt";
      computer.model_state = fake.nextModelState;
      computer.models = fake.models;
      computer.applied_model = fake.models[0]?.model_ref ?? null;
      return ok({ state: "ready", version: "1.0.0", computer });
    }
    if (action === "connection" && method === "GET") return ok({ state: states[computer.id] ?? "idle", error: null });
    if (method === "PATCH" && !action) {
      const { default_model, model_source } = body as Pick<Computer, "default_model" | "model_source">;
      if (default_model) {
        computer.default_model = default_model;
        computer.applied_model = default_model;
        computer.model_state = "ready";
      } else {
        computer.model_source = model_source;
        computer.ai_connected = model_source !== "none" && model_source !== "chatgpt";
      }
      return ok({ computer });
    }
    if (action === "oauth/start" && method === "POST") {
      return ok({ status: "pending", flow_id: "flow_1", auth_url: computerAuthUrl });
    }
    if ((action === "oauth/flow_1" && method === "GET") || (action === "oauth/flow_1/cancel" && method === "POST")) {
      const status = method === "GET" ? fake.oauthStatus : fake.oauthCancelStatus;
      if (status === "completed") {
        computer.ai_connected = true;
        computer.model_source = "chatgpt";
        computer.chatgpt_signed_in = true;
        computer.model_state = "ready";
        computer.models = [...(computer.models ?? []),
          { model_ref: "openai/gpt-5.5-chatgpt", display_name: "GPT-5.5 (ChatGPT)", auth_type: "chatgpt_oauth" },
        ];
      }
      return ok({ status });
    }
    throw new Error(`Unexpected computer request: ${method} ${path}`);
  }
  return fake;
}
