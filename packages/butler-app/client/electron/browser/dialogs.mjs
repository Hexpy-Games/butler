import { settleStill } from "./guarded-bitmap.mjs";
import { enqueueStill, drainStills, settlePendingStill } from "./still-delivery.mjs";
import { shortId } from "./ids.mjs";
import { browserEvent } from "./events.mjs";

export const DIALOG_TIMEOUT_MS = 120_000;
export function publicDialog(tab) {
  const dialog = tab.dialog;
  if (!dialog) return null;
  const { id, epoch, type, message, defaultPrompt, origin, deadline, printers } = dialog;
  return { id, epoch, type, message, defaultPrompt, origin, deadline, printers, approvalRequired: (tab.agent || tab.driven) && tab.holder !== "user", untrusted: true };
}
export function beginDialog(browser, tab, value, callback) {
  if (tab.dialog) return;
  const dialog = { id: shortId("d"), epoch: tab.epoch, type: value.type, message: String(value.message ?? ""),
    defaultPrompt: String(value.defaultPrompt ?? ""), origin: value.url ?? value.origin ?? tab.url, deadline: Date.now() + DIALOG_TIMEOUT_MS,
    sessionId: value.sessionId, beforeUnloadClose: value.beforeUnloadClose, pageBeforeUnload: value.pageBeforeUnload, navigation: value.navigation, callback };
  tab.dialog = dialog; tab.waiting = true;
  for (const finish of tab.dialogWaiters ?? []) finish();
  dialog.timer = setTimeout(() => { void resolveDialog(browser, tab, { accept: false }, "timeout"); }, DIALOG_TIMEOUT_MS);
  browserEvent(browser, tab, "dialog_opened", { dialog: publicDialog(tab) });
  // The last completed still is available while the page's synchronous dialog is waiting.
  browser.publish(); browser.sync(tab);
  tab.closeDialog?.();
}
export async function resolveDialog(browser, tab, answer, reason = "answered", resuming = false) {
  const dialog = tab.dialog;
  if (!dialog || dialog.answering) return;
  if (!answer.accept && dialog.type === "beforeunload") tab.closedByUser = false;
  dialog.answering = true; clearTimeout(dialog.timer);
  if (dialog.callback) dialog.callback(answer);
  else if (dialog.native) dialog.native(answer.accept, answer.value);
  else if (!dialog.beforeUnloadClose && tab.view && !tab.view.webContents.isDestroyed()) {
    await tab.view.webContents.debugger.sendCommand("Page.handleJavaScriptDialog", { accept: answer.accept === true, promptText: answer.value ?? "" }, dialog.sessionId).catch(() => {});
  }
  if (tab.dialog === dialog) tab.dialog = null;
  tab.waiting = Boolean(tab.dialog);
  browserEvent(browser, tab, answer.accept ? "dialog_accepted" : "dialog_cancelled", { dialog: dialog.id, dialog_type: dialog.type, reason });
  if (!resuming) settlePendingStill(tab, reason === "timeout" ? "timeout" : "pixels_not_captured");
  browser.publish(); browser.sync(tab);
}
/** Only agent/agent-driven tabs subscribe to CDP dialog events. */
export function wireDialogs(browser, tab) {
  if (tab.debugDialogs) return;
  tab.debugDialogs = true;
  const contents = tab.view.webContents;
  void contents.debugger.sendCommand("Page.enable").catch(() => {});
  contents.debugger.on("message", (_event, method, value, sessionId) => {
    if (method === "Page.javascriptDialogOpening") beginDialog(browser, tab, { ...value, beforeUnloadClose: value.type === "beforeunload" && tab.closeRequested, sessionId: sessionId || undefined });
    if (method === "Page.javascriptDialogClosed" && tab.dialog && !tab.dialog.answering && !tab.dialog.callback && !tab.dialog.beforeUnloadClose) {
      browserEvent(browser, tab, "dialog_cancelled", { dialog: tab.dialog.id, dialog_type: tab.dialog.type, reason: "page_closed" });
      settlePendingStill(tab, "pixels_not_captured");
      clearTimeout(tab.dialog.timer); tab.dialog = null; tab.waiting = false; browser.publish(); browser.sync(tab);
    }
    if (method === "Page.fileChooserOpened") {
      // An approved upload step answers its own chooser; any other chooser needs the owner.
      const upload = tab.pendingUpload;
      if (upload) void contents.debugger.sendCommand("DOM.setFileInputFiles", { files: [upload.path], backendNodeId: value.backendNodeId }, sessionId || undefined)
        .then(() => upload.done({ status: "completed", files: 1 }), () => upload.done({ status: "unknown", reason: "upload_failed" }));
      else browserEvent(browser, tab, "file_chooser", { reason: "owner_required" });
    }
  });
  void contents.debugger.sendCommand("Page.setInterceptFileChooserDialog", { enabled: true }).catch(() => {});
}
export function pendingDialog(tab) {
  return { status: "dialog_pending", tab: tab.id, url: tab.url, epoch: tab.epoch, dialog: publicDialog(tab) };
}
export async function answerDialog(browser, tab, args, deliverStill) {
  if (!tab.dialog || tab.dialog.id !== args.dialog || tab.dialog.epoch !== tab.epoch) return { status: "not_dispatched", reason: "stale_dialog" };
  const evidence = tab.pendingStill;
  const marker = evidence?.id ? { still_pending: { id: evidence.id, session: evidence.session } } : {};
  const close = tab.dialog.beforeUnloadClose || tab.dialog.closeOnLeave;
  await resolveDialog(browser, tab, args, "answered", true);
  if (close && args.accept === true) { settlePendingStill(tab, "document_changed"); browser.close(tab.id); return { status: "ok", tab: tab.id }; }
  const resumed = (tab.pendingBatch ?? []).findLastIndex(step => step.reason === "dialog_pending");
  const steps = tab.pendingBatch ?? [];
  if (resumed >= 0) {
    const settled = tab.view && !tab.view.webContents.isDestroyed() && (tab.stills === false || await settleStill(tab));
    if (!tab.dialog) enqueueStill(tab, resumed, tab.epoch, evidence?.deliver ?? deliverStill, true, settled ? undefined : "capture_unavailable");
  }
  if (tab.dialog) { tab.pendingBatch = steps; return { ...pendingDialog(tab), steps, ...marker }; }
  tab.pendingBatch = null; tab.pendingStill = null;
  return { status: "ok", tab: tab.id, epoch: tab.epoch, url: tab.url, steps: steps.map(step => step.reason === "dialog_pending" ? { ...step, status: "completed", reason: undefined } : step), ...marker };
}
/**
 * The page's own answer before a user closes or navigates its tab: `false` only when a beforeunload
 * handler asked and the user chose to stay. A document that cannot run script (a `sandbox` CSP file, a
 * bare image) has no handler to ask and refuses the preflight; that, or an empty answer, is no objection.
 */
export function unloadPreflight(contents) {
  // An objecting page cannot reject: page-controls defines __butlerBeforeUnload non-configurable and it returns false explicitly.
  // webContents.executeJavaScript waits for loading to finish; the preflight must answer now.
  return contents.mainFrame.executeJavaScript("window.__butlerBeforeUnload?.() ?? true").then(answer => answer !== false, () => true);
}
export async function requestClose(browser, tab) {
  if (tab) await drainStills(tab);
  if (!tab) return Promise.resolve({ status: "ok" });
  if (tab.dialog) {
    // A close while the page asks to leave: leaving closes the tab, staying keeps it.
    if (tab.dialog.type === "beforeunload") tab.dialog.closeOnLeave = true;
    return Promise.resolve(pendingDialog(tab));
  }
  const contents = tab.view?.webContents;
  if (!contents || contents.isDestroyed() || tab.status === "crashed" || !contents.getURL()) { browser.close(tab.id); return Promise.resolve({ status: "ok" }); }
  return new Promise(resolve => {
    let settled = false;
    const finish = result => {
      if (settled) return;
      settled = true; tab.closeRequested = false; tab.closeDialog = null; clearTimeout(timer);
      contents.removeListener("will-prevent-unload", prevented); contents.removeListener("destroyed", closed); resolve(result);
    };
    const prevented = () => {
      if (!tab.dialog) beginDialog(browser, tab, { type: "beforeunload", message: tab.title, beforeUnloadClose: true });
      else tab.dialog.beforeUnloadClose = true;
      finish(pendingDialog(tab));
    };
    const closed = () => { setImmediate(() => browser.close(tab.id)); finish({ status: "ok", tab: tab.id }); };
    const timer = setTimeout(() => finish({ status: "unknown", reason: "close_interrupted" }), 4500);
    contents.once("will-prevent-unload", prevented); contents.once("destroyed", closed);
    browser.detach(tab);
    tab.closeRequested = true;
    tab.closeDialog = () => finish(pendingDialog(tab));
    if (!tab.agent && !tab.driven) {
      void unloadPreflight(contents).then(accept => {
        if (accept && browser.tabs.get(tab.id) === tab) browser.close(tab.id);
        else finish({ status: "not_dispatched", reason: "owner_cancelled" });
      });
    } else contents.close({ waitForBeforeUnload: true });
  });
}
