// test-category: security
import { strict as assert } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { browserAgentApp, waitBrowser } from "../support/browser-agent-app";
import { hostResolverRules, publicResolverPatch } from "../support/signin-fixtures";

const evidence = process.env.BUTLER_BROWSER_EVIDENCE;
assert.ok(evidence);
mkdirSync(evidence, { recursive: true });
const fixture = Bun.serve({
  hostname: "127.0.0.1", port: 0,
  fetch(request, server) {
    const html = new URL(request.url).pathname === "/child" ? `<!doctype html>
      <button onclick="parent.postMessage(++window.clicks, '*')">Framed</button>
      <script>window.clicks = 0;</script>` : `<!doctype html>
      <button onclick="window.clicks++">Main</button>
      <iframe name="child" src="http://www.fixture-evil.test:${server.port}/child"></iframe>
      <script>
        window.clicks = 0;
        window.framedClicks = 0;
        addEventListener("message", event => { window.framedClicks = event.data; });
        window.detected = [];
        const record = name => { if (!window.detected.includes(name)) window.detected.push(name); };
        const big = Array.from({ length: 50 }, () =>
          Object.fromEntries(Array.from({ length: 500 }, (_, index) => ["key" + index, index])));
        const time = run => {
          const start = performance.now();
          run();
          return performance.now() - start;
        };
        setInterval(() => {
          const table = time(() => console.table(big));
          const log = Math.max(time(() => console.log(big)), time(() => console.log(big)));
          console.clear();
          if (log > 0 && table > 10 * log) record("performance");
          let calls = 0;
          const fn = function () {};
          fn.toString = () => { calls++; return "function () {}"; };
          console.log(fn);
          if (calls === 2) record("function-to-string");
          if (time(() => Function("debugger")()) > 100) record("debugger");
        }, 300);
      </script>`;
    return new Response(html, { headers: { "content-type": "text/html; charset=utf-8" } });
  },
});
const url = `http://www.fixture-shop.test:${fixture.port}/`;
process.env.BUTLER_SMOKE_ELECTRON_ARGS = JSON.stringify([...JSON.parse(process.env.BUTLER_SMOKE_ELECTRON_ARGS ?? "[]"), hostResolverRules()]);
const app = await browserAgentApp(evidence, () => null);
const module = `process.getBuiltinModule('module').createRequire(${JSON.stringify(join(process.cwd(), "packages/butler-app/client/electron/package.json"))})`;
const contents = (id: string) => `globalThis.browserAgentSubject.tabs.get(${JSON.stringify(id)})?.view?.webContents`;
const nativeWorlds = (id: string) => app.main<boolean[]>(`(() => {
  const tab = globalThis.browserAgentSubject.tabs.get(${JSON.stringify(id)});
  return [...tab.nativeContexts]
    .filter(([token]) => tab.nativeFrames.has(token) && !tab.nativeFrames.get(token).isDestroyed())
    .map(([, { sessionId }]) => Boolean(sessionId)).sort();
})()`);
const execute = <T>(op: string, tab: string | undefined, args: unknown = {}) =>
  app.main<T>(`globalThis.browserAgentSubject.execute(${JSON.stringify({ op, tab, args, session: "general" })})`);
const results: Record<string, unknown> = {};

try {
  await app.main(publicResolverPatch(module));
  await app.call("open");
  const opened = await execute<{ status: string; tab: string }>("tab.open", undefined, { url });
  assert.equal(opened.status, "ok", JSON.stringify(opened));
  for (const name of ["Main", "Framed"]) {
    const observation = await execute<{ status: string; obs: string; nodes: { name: string; ref: string }[] }>("tab.observe", opened.tab);
    assert.equal(observation.status, "ok", JSON.stringify(observation));
    const node = observation.nodes.find(node => node.name === name);
    assert.ok(node, `observed ${name}`);
    const args = { observation: observation.obs, steps: [{ action: "click", ref: node.ref }] };
    const prepared = await execute<{ status: string; steps: unknown[] }>("tab.prepare", opened.tab, args);
    assert.equal(prepared.status, "ok", JSON.stringify(prepared));
    const acted = await execute<{ steps: { status: string }[] }>("tab.act", opened.tab, { ...args, prepared_steps: prepared.steps });
    assert.equal(acted.steps[0]?.status, "completed", JSON.stringify(acted));
  }
  assert.deepEqual(await nativeWorlds(opened.tab), [false, true]);
  const clicks = await app.main<{ clicks: number; framedClicks: number }>(
    `${contents(opened.tab)}.executeJavaScript("({ clicks: window.clicks, framedClicks: window.framedClicks })")`,
  );
  results.butler = clicks;
  assert.equal(clicks.clicks, 1);
  assert.equal(clicks.framedClicks, 1);
  await app.main(`new Promise(resolve => {
    const contents = ${contents(opened.tab)};
    contents.once("did-finish-load", () => resolve(true));
    contents.reload();
  })`);
  await waitBrowser(() => app.main(`${contents(opened.tab)}.executeJavaScript("Boolean(window.detected)")`), "the reloaded detector is ready");
  const observation = await execute<{ status: string }>("tab.observe", opened.tab);
  assert.equal(observation.status, "ok", JSON.stringify(observation));
  assert.deepEqual(await nativeWorlds(opened.tab), [false, true]);
  await Bun.sleep(2000);
  const detected = await app.main<string[]>(`${contents(opened.tab)}.executeJavaScript("window.detected")`);
  results.butler = { ...clicks, detected };
  assert.deepEqual(detected, []);

  const mine = await app.call<string>("create", { url });
  await waitBrowser(() => app.main(`${contents(mine)}?.executeJavaScript("Boolean(window.detected)")`), "the user's detector is ready");
  await Bun.sleep(2000);
  results.mine = await app.main(`${contents(mine)}.executeJavaScript("window.detected")`);
  assert.deepEqual(results.mine, []);

  await app.main(`${contents(opened.tab)}.debugger.sendCommand("Runtime.enable")`);
  await Bun.sleep(2000);
  const control = await app.main<string[]>(`${contents(opened.tab)}.executeJavaScript("window.detected")`);
  results.control = control;
  assert.ok(control.includes("performance"), JSON.stringify(control));
  writeFileSync(join(evidence, "result.json"), JSON.stringify({ ok: true, ...results }, null, 2));
} catch (error) {
  writeFileSync(join(evidence, "failure.json"), JSON.stringify({ error: String(error), results, state: await app.call("state").catch(() => null) }, null, 2));
  throw error;
} finally {
  try { await app.stop(); } finally { fixture.stop(true); }
}
