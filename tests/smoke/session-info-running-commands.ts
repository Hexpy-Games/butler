/** Stub run_command background ×2 → session info shows a running row (with port) and an exited row → stop and remove clear them. */
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { createNativeAppServer, freePort } from "../support/native-app-server.ts";
import { launchSmokeBrowser, runSmokeCases } from "../support/smoke-browser.ts";
import { waitBrowser } from "../support/browser-agent-app.ts";

const cases = captureCells(["light", "dark"]);
if (await runSmokeCases(cases, "BUTLER_RUNNING_COMMANDS_CASE", import.meta.path, { isolate: true })) process.exit(0);
const theme = process.env.BUTLER_RUNNING_COMMANDS_CASE ?? "light";
const shots = resolve(process.env.BUTLER_SMOKE_SCREENSHOTS ?? "/tmp/butler-running-commands-shots");
mkdirSync(shots, { recursive: true });
const ask = "Start the local server";
const port = await freePort();
// The runner's own Bun: the smoke depends on no other runtime on the host.
const bun = JSON.stringify(process.execPath);
const command = `${bun} -e "Bun.serve({ hostname: '127.0.0.1', port: ${port}, fetch: () => new Response('ok') })"`;
const failing = `${bun} -e "process.exit(1)"`;
const server = await createNativeAppServer({
  uiRoot: resolve(process.env.BUTLER_SMOKE_UI_ROOT ?? "packages/butler-app/client/ui/dist"),
  stubReply: request => request.stream ? "Started." : "{}",
  stubToolCall: request => {
    // The turn's rounds: the server, then the exiting check, then the reply.
    const results = (request.messages as { role?: string }[]).filter(message => message.role === "tool").length;
    if (results >= 2 || !request.stream || !JSON.stringify(request.messages).includes(ask)) return null;
    return results === 0
      ? { name: "run_command", arguments: { command, state_effect: "read_only", background: true, port, summary: "Start the server", wake: "exit" } }
      : { name: "run_command", arguments: { command: failing, state_effect: "read_only", background: true, summary: "Start the check" } };
  },
});
const browser = await launchSmokeBrowser().catch(async error => { await server.stop(); throw error; });
const listening = () => fetch(`http://127.0.0.1:${port}/`).then(() => true, () => false);
try {
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "ko", appearance_theme: theme, reduce_motion: true, access_mode: "full_access" }) });
  const { session } = await server.api<{ session: { id: string } }>("/sessions", { method: "POST", body: JSON.stringify({ kind: "chat", title: "Server task" }) });
  await server.api("/messages", { method: "POST", body: JSON.stringify({ chat_id: session.id, text: ask, client_message_id: crypto.randomUUID() }) });
  await waitBrowser(async () => (await server.api<{ latest_turn?: { state: string } }>(`/session-view?session_id=${session.id}`)).latest_turn?.state === "delivered", "turn delivered");
  if (!await listening()) {
    const jobs = await server.api(`/sessions/${session.id}/background-commands`);
    assert.fail(`the background server answers after the turn: ${JSON.stringify(jobs)}`);
  }

  const page = await browser.newPage({ viewport: { width: 1440, height: 1050 }, deviceScaleFactor: 2, reducedMotion: "reduce" });
  await page.addInitScript(id => localStorage.setItem("butler:app-ui-state:v1", JSON.stringify({
    schema: "butler.app-ui-state.v1", cached_at: new Date().toISOString(), active_session_id: id, left_open: true, right_open: false,
  })), session.id);
  await server.signIn(page);
  await page.goto(server.url);
  await page.locator('[data-test-class~="conversation"]').waitFor();
  await page.locator('[data-test-class="session-info-toggle"]').click();
  const aside = page.getByRole("complementary", { name: "세션 정보", exact: true });
  const rows = aside.locator('[data-test-class="running-command-row"]');
  const running = rows.and(aside.locator('[data-command-state="running"]'));
  const exited = rows.and(aside.locator('[data-command-state="exited"]'));
  await waitBrowser(async () => await running.count() === 1 && await exited.count() === 1, "one running and one exited row");
  // A command that wakes shows its name; another shows itself.
  await running.getByText("Start the server", { exact: true }).waitFor();
  assert.equal(await running.getByText(command, { exact: true }).isVisible(), false);
  await exited.getByText(failing, { exact: true }).waitFor();
  const section = aside.locator('[data-session-section="commands"]');
  const capture = async (state: string) => {
    if (!smokeCapture) return;
    await page.mouse.move(0, 0);
    await aside.screenshot({ path: join(shots, `running-commands-${state}-${theme}.png`), animations: "disabled" });
    await section.screenshot({ path: join(shots, `running-commands-${state}-${theme}-crop.png`), animations: "disabled" });
  };
  await capture("collapsed");
  for (const row of [running, exited]) await row.getByRole("button", { expanded: false }).click();
  await running.getByText(command, { exact: true }).waitFor();
  await capture("expanded");

  await running.locator('[data-test-class="running-command-stop"]').click();
  await waitBrowser(async () => await running.count() === 0, "stop removes the running row");
  await waitBrowser(async () => !await listening(), "stop ends the server");
  await exited.locator('[data-test-class="running-command-remove"]').click();
  await waitBrowser(async () => await rows.count() === 0, "remove clears the exited row");
} finally { await browser.close(); await server.stop(); }
