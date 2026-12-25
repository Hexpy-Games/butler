import { createAppLogWriter } from "./writer.mjs";
import { normalizeCrash } from "../ui-crash-log.mjs";

import { appMessage } from "./messages.mjs";

let writer;
export function appLog(level, category, event, attrs = {}, extra = {}) {
  writer?.record({ level, category, event, msg: appMessage(event), attrs, ...extra });
}
export function networkLog(event, raw, attrs = {}) {
  try { appLog("DEBUG", "http.client", event, { ...attrs, url: new URL(raw).origin }); } catch { /* No non-web URLs. */ }
}
const LEVELS = new Set(["INFO", "ERROR", "DEBUG", "TRACE"]);
const CATEGORIES = new Set(["app.ui", "http.client"]);
const EVENTS = new Set(["ui.send", "ui.stop", "ui.model_pick", "ui.retry", "ui.error", "image.fetch"]);
const TRACE = /^00-(?!0{32})([a-f0-9]{32})-(?!0{16})([a-f0-9]{16})-[a-f0-9]{2}$/u;

export function installAppLogging({ app, ipcMain, dataRoot, getVersion, readConfig, readSettings, isSender, isWriter = () => true, resetUnsettled = () => false }) {
  const pause = pauseForReset(resetUnsettled, () => { void refresh(); });
  writer = createAppLogWriter(dataRoot, () => isWriter() && !pause.active());
  const limits = new WeakMap();
  ipcMain.on("butler:app-log", (event, row) => {
    if (!isSender(event) || !validateRenderer(row)) return;
    const now = Date.now();
    const budget = limits.get(event.sender) ?? { start: now, count: 0 };
    if (now - budget.start >= 1000) { budget.start = now; budget.count = 0; }
    limits.set(event.sender, budget);
    if (++budget.count > 100) return;
    const trace = row.traceparent?.match(TRACE);
    writer.record({ level: row.level, category: row.category, event: row.event, msg: appMessage(row.event),
      ...(trace ? { trace_id: trace[1], span_id: trace[2] } : {}),
      ...(row.chat_id ? { chat_id: row.chat_id } : {}), ...(row.turn_id ? { turn_id: row.turn_id } : {}),
      attrs: row.attrs ?? {} }, "app.renderer");
  });
  wrapHandlers(ipcMain);
  let refreshing, expiryRefresh, refreshPending = false, stopped = false;
  const refresh = () => {
    if (stopped || !isWriter()) return Promise.resolve();
    refreshPending = true;
    refreshing ??= (async () => {
      do {
        refreshPending = false;
        try {
          const config = committedConfig(await readConfig(), await readSettings?.());
          if (stopped) break;
          clearTimeout(expiryRefresh);
          expiryRefresh = fullExpiryTimer(config, refresh);
          if (config) writer.configure(config);
          await writer.flush();
        } catch { /* Keep last effective level while reconnecting; full still expires locally. */ }
      } while (refreshPending);
    })().finally(() => { refreshing = undefined; });
    return refreshing;
  };
  ipcMain.handle("butler:app-log-change", async (event, action) => {
    if (!isSender(event) || !isWriter()) return;
    if (action === "clear") await writer.clear();
    else await refresh();
  });
  let version = "unknown";
  const ready = Promise.resolve().then(getVersion).then(value => {
    version = value; appLog("INFO", "lifecycle", "app.start", { version });
  }).catch(() => appLog("ERROR", "lifecycle", "app.version_failed"));
  void ready;
  app.on("render-process-gone", (_event, _contents, details) => appLog("ERROR", "app.ui", "renderer.crash", details));
  app.on("child-process-gone", (_event, details) => appLog("ERROR", "lifecycle", "process.crash", details));
  return {
    refresh,
    resume: pause.resume, whileClosed: pause.whileClosed,
    secrets(headers) { for (const [key, value] of Object.entries(headers ?? {})) if (/^(authorization|x-butler-admin)$/iu.test(key)) writer.remember(value); },
    crash(input) {
      const error = normalizeCrash(input, version);
      writer.record({ level: "ERROR", category: "app.ui", event: "ui.error", msg: appMessage("ui.error", error.scope), error }, "app.renderer");
    },
    async quit() { stopped = true; clearTimeout(expiryRefresh); await writer.quit(); },
    updater(updater) {
      updater.on("error", error => appLog("ERROR", "lifecycle", "update.failed", {}, { error: { message: error.message } }));
      for (const event of ["update-available", "update-not-available", "update-downloaded"]) updater.on(event, () => appLog("INFO", "lifecycle", `update.${event}`));
    },
    spawn(child) {
      appLog("INFO", "lifecycle", "agent.spawn", { pid: child.pid });
      child.once("exit", (code, signal) => appLog(code === 0 ? "INFO" : "ERROR", "lifecycle", "agent.exit", { code, signal }));
      child.once("error", error => appLog("ERROR", "lifecycle", "agent.spawn_failed", { code: error.code }));
      return child;
    },
  };
}

// An unsettled full reset still has to move logs/app, and Windows cannot move
// a folder with an open file: paused, the App touches nothing there. The
// Agent's journal decides, not its answer, which can be lost once recorded.
function pauseForReset(resetUnsettled, onResume) {
  let paused = resetUnsettled(), sending = 0;
  const resume = () => {
    if (!paused || sending || resetUnsettled()) return;
    paused = false;
    onResume();
  };
  return {
    active: () => paused,
    resume,
    /** Sends a reset with every log file closed; a refused one resumes, one the Agent recorded stays paused. */
    async whileClosed(send) {
      sending += 1; paused = true;
      try { await writer.release(); return await send(); }
      finally { sending -= 1; resume(); }
    },
  };
}

// Settings commit before the logger worker applies them. Never restore a stale full level.
function committedConfig(view, settings) {
  if (!settings) return view;
  const enabled = settings.diagnostics_enabled !== false;
  return { ...view, effective: {
    level: enabled ? settings.log_level ?? view?.effective?.level ?? "standard" : "standard",
    category_levels: enabled ? settings.log_category_levels ?? view?.effective?.category_levels ?? {} : {},
  }, full_expires_at: enabled ? settings.log_full?.expires_at ?? view?.full_expires_at : null };
}

function fullExpiryTimer(config, refresh) {
  const expiry = Date.parse(config?.full_expires_at);
  if (config?.effective?.level !== "full" || !(expiry > Date.now())) return;
  return setTimeout(refresh, expiry - Date.now()).unref();
}

function validateRenderer(row) {
  if (!row || typeof row !== "object" || !LEVELS.has(row.level) || !CATEGORIES.has(row.category) || !EVENTS.has(row.event)) return false;
  if (Object.keys(row).some(key => !["level", "category", "event", "traceparent", "chat_id", "turn_id", "attrs"].includes(key))) return false;
  if (row.traceparent !== undefined && (typeof row.traceparent !== "string" || !TRACE.test(row.traceparent))) return false;
  for (const key of ["chat_id", "turn_id"]) if (row[key] !== undefined && (typeof row[key] !== "string" || row[key].length > 128)) return false;
  if (row.attrs !== undefined && (!row.attrs || Array.isArray(row.attrs) || typeof row.attrs !== "object")) return false;
  if (Object.entries(row.attrs ?? {}).some(([key, value]) => key.length > 128 || !["string", "number", "boolean"].includes(typeof value))) return false;
  if (row.category === "http.client" ? row.event !== "image.fetch" || row.level !== "DEBUG"
    : row.event === "image.fetch" || (row.event === "ui.error" ? row.level !== "ERROR" : row.level !== "INFO")) return false;
  try { return Buffer.byteLength(JSON.stringify(row)) <= 16 * 1024; } catch { return false; }
}

function wrapHandlers(ipcMain) {
  // Wrap the existing handlers, preserving their sender checks, values and failures.
  const handle = ipcMain.handle.bind(ipcMain);
  ipcMain.handle = (name, listener) => handle(name, async (event, ...args) => {
    const start = performance.now();
    try {
      if (writer.enabled("ipc", "TRACE")) writer.record({ level: "TRACE", category: "ipc", event: "ipc.payload", msg: appMessage("ipc.payload"), attrs: { name } }, "app.main", args);
      const result = await listener(event, ...args);
      return result;
    } finally { appLog("DEBUG", "ipc", "ipc.completed", { name }, { duration_ms: performance.now() - start }); }
  });
}
