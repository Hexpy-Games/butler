import { spawn } from "node:child_process";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, parse, resolve } from "node:path";
import { parseArgs } from "node:util";
import { DEMO_MODEL, SEED_CHATS } from "./review-content.ts";

const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  allowPositionals: true,
  options: {
    dir: { type: "string" },
    agent: { type: "string" },
    port: { type: "string", default: "28765" },
    "model-port": { type: "string", default: "28766" },
    host: { type: "string" },
    "no-tunnel": { type: "boolean" },
    cloudflared: { type: "string" },
    "token-file": { type: "string" },
  },
});
const [command] = positionals;
const home = process.env.HOME || homedir();
const dir = resolve(values.dir ?? process.env.BUTLER_REVIEW_DIR ?? join(home, "butler-review"));
const agent = values.agent ?? process.env.BUTLER_REVIEW_AGENT;
const host = values.host ?? process.env.BUTLER_REVIEW_HOST;
const cloudflared = values.cloudflared ?? process.env.BUTLER_REVIEW_CLOUDFLARED ?? join(home, "opt", "cloudflared");
const tokenFile = values["token-file"] ?? join(home, ".config", "butler-review", "tunnel-token");
const noTunnel = values["no-tunnel"];
const data = join(dir, "data");
const logs = join(dir, "logs");
const pidFile = join(dir, "pids.json");
const codeFile = join(dir, "code.txt");
const authDir = join(data, "app", "runtime", "auth");
const gateway = `http://127.0.0.1:${values.port}`;
const modelUrl = `http://127.0.0.1:${values["model-port"]}`;
const agentEnv = {
  ...Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith("BUTLER_E2E_"))),
  BUTLER_DATA: data,
  BUTLER_APP_SERVER_HOST: "127.0.0.1",
  BUTLER_APP_SERVER_PORT: values.port,
  BUTLER_OLLAMA_BASE_URL: modelUrl,
  BUTLER_SERVICE_MANAGER: "off",
  BUTLER_SECRET_STORE: "file",
  BUTLER_METRICS_ENABLED: "0",
  BUTLER_CLOUD_API_URL: "http://127.0.0.1:9",
};

type Pids = Partial<Record<"model" | "agent" | "tunnel", number>>;
const pids: Pids = existsSync(pidFile) ? JSON.parse(readFileSync(pidFile, "utf8")) : {};

function running(pid: number | undefined): pid is number {
  if (!Number.isSafeInteger(pid) || pid! <= 0) return false;
  try {
    process.kill(pid!, 0);
    return true;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ESRCH") throw error;
    return false;
  }
}

function status() {
  for (const [name, pid] of Object.entries(pids)) {
    console.log(`${name} ${pid}: ${running(pid) ? "running" : "stopped"}`);
  }
  console.log(`Address: ${noTunnel ? gateway : `https://${host}`}`);
  if (existsSync(codeFile)) console.log(`Invite code: ${readFileSync(codeFile, "utf8").trim()}`);
}

async function launch(name: keyof Pids, program: string, args: string[], env = process.env) {
  const log = join(logs, `${name}.log`);
  const fd = openSync(log, "a");
  try {
    const child = spawn(program, args, { detached: true, windowsHide: true, stdio: ["ignore", fd, fd], env });
    const pid = await new Promise<number>((ready, reject) => {
      child.once("spawn", () => ready(child.pid!));
      child.once("error", () => reject(new Error(`Could not start ${program}. See ${log}`)));
    });
    pids[name] = pid;
    child.unref();
  } finally {
    closeSync(fd);
  }
}

async function request(method: string, path: string, body?: object) {
  const { token } = JSON.parse(readFileSync(join(authDir, "local-agent-auth.json"), "utf8"));
  const { secret } = JSON.parse(readFileSync(join(authDir, "local-admin.json"), "utf8"));
  const response = await fetch(`${gateway}${path}`, {
    method,
    headers: { Authorization: `Bearer ${token}`, "X-Butler-Admin": secret, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    redirect: "error",
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw new Error(`${method} ${path} returned HTTP ${response.status}`);
  return (await response.json()).data;
}

async function seed() {
  const registered = await request("POST", "/model-catalog/local-models", {
    provider_id: "local",
    api_type: "openai_compatible",
    platform: "ollama",
    server_url: modelUrl,
    model_id: DEMO_MODEL,
    display_name: DEMO_MODEL,
    api_key: "review-demo",
    context_window_tokens: 131_072,
    source: "discovered",
  });
  await request("PATCH", "/settings", { model: registered.model.model_ref });
  if (host) await request("PATCH", "/settings", { security: { allowed_hosts: [host] } });
  for (const { title, prompt } of SEED_CHATS) {
    const { session } = await request("POST", "/sessions", { kind: "chat" });
    const chat = encodeURIComponent(session.id);
    const { accepted } = await request("POST", "/messages", { chat_id: session.id, text: prompt, client_message_id: crypto.randomUUID() });
    let state: string | undefined;
    const deadline = Date.now() + 60_000;
    while (Date.now() < deadline) {
      const { turns } = await request("GET", `/turns?chat_id=${chat}`);
      state = turns.find((turn: { id: string }) => turn.id === accepted.turn_id)?.state;
      if (state && ["delivered", "cancelled", "failed", "runtime_fault"].includes(state)) break;
      await Bun.sleep(100);
    }
    if (state !== "delivered") throw new Error(`Seed turn did not finish for ${title}. See ${join(logs, "agent.log")}`);
    await request("PATCH", `/sessions/${chat}`, { title });
  }
  const invite = Bun.spawnSync([agent!, "remote", "invite", "--uses", "20", "--days", "30"], {
    env: agentEnv, stdout: "pipe", stderr: "pipe",
  });
  const code = /^Invite code: (\d{12})\s*$/m.exec(invite.stdout.toString())?.[1];
  if (invite.exitCode !== 0 || !code) throw new Error("Could not create the review invite");
  writeFileSync(codeFile, `${code}\n`, { mode: 0o600 });
}

async function start() {
  if (Object.values(pids).some(running)) {
    console.log("already running");
    status();
    return;
  }
  let tunnelToken: string | undefined;
  if (!noTunnel) {
    if (!existsSync(cloudflared)) throw new Error(`Missing cloudflared binary: ${cloudflared}`);
    if (!existsSync(tokenFile)) throw new Error(`Missing tunnel token file: ${tokenFile}`);
    tunnelToken = readFileSync(tokenFile, "utf8").trim();
  }
  mkdirSync(logs, { recursive: true });
  delete pids.model;
  delete pids.agent;
  delete pids.tunnel;
  try {
    await launch("model", process.execPath, [join(import.meta.dir, "review-model.ts"), "--port", values["model-port"]]);
    await launch("agent", agent!, [], agentEnv);
    const deadline = Date.now() + 60_000;
    let healthy = false;
    while (running(pids.agent) && Date.now() < deadline) {
      const health = await request("GET", "/health").catch(() => undefined);
      if (health?.ok) {
        healthy = true;
        break;
      }
      await Bun.sleep(100);
    }
    if (!healthy) throw new Error(`Agent failed to become healthy. See ${join(logs, "agent.log")}`);
    if (!existsSync(codeFile)) await seed();
    if (!noTunnel) {
      await launch("tunnel", cloudflared, ["tunnel", "--no-autoupdate", "run"], { ...process.env, TUNNEL_TOKEN: tunnelToken });
    }
    writeFileSync(pidFile, `${JSON.stringify(pids)}\n`);
  } catch (error) {
    if (running(pids.agent)) {
      const result = Bun.spawnSync([agent!, "stop", "--data", data], { env: agentEnv, stdout: "ignore", stderr: "ignore" });
      if (result.exitCode !== 0 && running(pids.agent)) process.kill(pids.agent, "SIGTERM");
    }
    for (const pid of [pids.model, pids.tunnel]) if (running(pid)) process.kill(pid, "SIGTERM");
    throw error;
  }
  status();
}

async function stop() {
  if (existsSync(data)) {
    const result = Bun.spawnSync([agent!, "stop", "--data", data], { env: agentEnv, stdout: "ignore", stderr: "ignore" });
    if (result.exitCode !== 0) throw new Error(`Agent stop failed. See ${join(logs, "agent.log")}`);
  }
  for (const pid of [pids.model, pids.tunnel]) {
    if (running(pid)) process.kill(pid, "SIGTERM");
  }
  rmSync(pidFile, { force: true });
}

try {
  if (positionals.length !== 1 || !["start", "stop", "teardown", "status"].includes(command)) {
    throw new Error("Usage: review-demo.ts <start|stop|teardown|status> [options]");
  }
  if (command !== "status" && !agent) throw new Error("Set --agent or BUTLER_REVIEW_AGENT");
  if ((command === "start" || command === "status") && !noTunnel && !host) {
    throw new Error("Set --host or BUTLER_REVIEW_HOST, or use --no-tunnel");
  }
  if (command === "start") await start();
  if (command === "status") status();
  if (command === "stop") await stop();
  if (command === "teardown") {
    if (dir === parse(dir).root) throw new Error("Specify a demo directory below the filesystem root");
    await stop();
    rmSync(dir, { recursive: true, force: true });
    console.log("The owner still needs to delete the tunnel and DNS record in Cloudflare.");
  }
} catch (error) {
  console.error(error instanceof Error && !(error instanceof SyntaxError) ? error.message : "Invalid demo data");
  process.exitCode = 1;
}
