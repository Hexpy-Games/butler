import { browserEvent, drainEvents } from "./events.mjs";
import { randomUUID } from "node:crypto";
import { startUse, endUse, finishUse, tabInUse, bindUse, releaseHold, pauseHold, idleReadTab, activeCalls } from "./usage.mjs";
import { nativeBindingCalled, syncUserHeld } from "./native-worlds.mjs";
import { wireDialogs, pendingDialog, answerDialog, requestClose, resolveDialog } from "./dialogs.mjs";
import { BrowserWindow } from "electron";
import { guardUrl, installNavigationGuard } from "./guard.mjs";
import { agentPopupAllowed } from "./popup-policy.mjs";
import { observeTab } from "./observe.mjs";
import { readTab } from "./reader-render.mjs";
import { prepareBatch, actBatch } from "./act.mjs";
import { screenshotTab, collectImage } from "./capture.mjs";
import { zoomTab } from "./zoom.mjs";
import { applySignedInPolicy, revokeSignedInSite, signedInPlace } from "./signed-in.mjs";
import { fillSignIn } from "./signin-fill.mjs";
import { fillInputs, inputFields } from "./input-fill.mjs";
import { clearOffer, saveOffer } from "./signin-offer.mjs";
import { promotable, promoteSignedIn } from "./signin-promote.mjs";
import { fillPay, inspectPay } from "./pay-fill.mjs";
import { makeAgentRoom } from "./capacity.mjs";
import { devtoolsRead, onLocalPage, watchDevtools } from "./devtools.mjs";
import { attachView } from "./view-capture.mjs";
import { loadOutsideNavigation } from "./settled-load.mjs";
import { isSecondaryPress } from "../butler-platform/browser-shortcuts.mjs";

/** The hidden App host (no window): the user sees none of its tabs. */
const HIDDEN_HOST = process.argv.some(arg => arg.startsWith("--butler-browser-host="));
/** The page size of a tab no pane shows. */
export const HIDDEN_PAGE = { width: 1280, height: 800 };
/** A shown agent page is never narrower than this, so sites keep their desktop layout; a narrower pane shows it scaled down. */
const MIN_PAGE_WIDTH = 1024;
/** Nor wider than this, so the model's 1024-px screenshot stays readable; a wider pane shows it scaled up. */
const MAX_PAGE_WIDTH = 1600;

export function controlTab(browser, tab, holder, sticky = false) {
  if (!tab || tab.owner === "mine" || tab.promoting) return;
  if (promotable(tab, holder)) { void promoteSignedIn(browser, tab).finally(() => controlTab(browser, tab, holder, sticky)); return; }
  // A pop-up the user took somewhere Butler may not go closes instead of returning.
  if (holder === "agent" && tab.opener && tab.holder === "user" && tab.url && !agentPopupAllowed(tab.policy ?? {}, tab.popupParentUrl, tab.url)) { browser.close(tab.id); return; }
  if (holder === "user") { if (tab.holder === "agent") pauseHold(browser, tab); releaseHold(browser, tab); hearTab(tab); } else tab.pausedTurns = null;
  if (tab.dialog) void resolveDialog(browser, tab, { accept: false }, "control_changed");
  tab.holder = holder; tab.sticky = sticky; tab.epoch++; tab.observation = null; tab.waiting = Boolean(tab.dialog);
  syncUserHeld(tab);
  if (holder !== "user") void browser.phoneLive.stop(tab.id);
  if (holder === "agent") { tab.signinStep = null; tab.payStep = null; }
  browser.publish();
}
/** A tab Butler opened plays sound from the user's first takeover until it closes. */
export function hearTab(tab) {
  if (!tab.muted) return;
  tab.muted = false;
  if (tab.view && !tab.view.webContents.isDestroyed()) tab.view.webContents.setAudioMuted(Boolean(tab.userMuted));
}
export function wireAgentTab(browser, tab) {
  const contents = tab.view.webContents;
  // A new document can get a new page widget without the emulated metrics, and
  // the page would then perceive the pane's size: every committed document
  // gets them again, wherever the tab is attached.
  contents.on("did-finish-load", () => { tab.loaded = true; emulation(tab); });
  contents.on("dom-ready", () => emulation(tab));
  contents.setBackgroundThrottling(false);

  const invalidateObservation = () => { tab.epoch++; tab.observation = null; browser.publish(); };
  contents.on("did-frame-navigate", (_event, _url, _code, _status, isMainFrame, processId, routingId) => {
    if (isMainFrame) { invalidateObservation(); return; }
    const bindings = tab.observation?.bindings;
    if (bindings) for (const [ref, frame] of bindings) {
      for (let ancestor = frame; ancestor; ancestor = ancestor.parent) {
        const { webFrame } = ancestor;
        // A destroyed frame's document is gone; reading its ids would throw.
        if (webFrame?.isDestroyed() || webFrame?.processId === processId && webFrame.routingId === routingId) {
          bindings.delete(ref);
          break;
        }
      }
    }
    browser.publish();
  });
  contents.on("did-navigate-in-page", (_event, _url, isMainFrame) => { if (isMainFrame) invalidateObservation(); });
  // A new top-level page holds no field Butler filled from a saved item.
  contents.on("did-navigate", () => { tab.vaultFilled = false; tab.userTyped = false; emulation(tab); });
  const takeover = input => {
    if (input.type === "mouseDown" && isSecondaryPress(input)) return;
    if (!tab.expectedInputs?.some(expected => expected.type === input.type && (expected.x === undefined || expected.x === input.x && expected.y === input.y)) && tab.holder === "agent" && ["mouseDown", "keyDown"].includes(input.type)) controlTab(browser, tab, "user");
  };
  contents.on("input-event", (_event, input) => takeover(input));
  contents.on("before-input-event", (event, input) => {
    if (tab.holder === "user" && input.type === "keyDown") tab.userTyped = true;
    if (tab.holder === "agent" && (tab.busy || tabInUse(browser, tab)) && !tab.expectedInputs?.some(expected => expected.type === input.type)) event.preventDefault();
    else takeover(input);
  });
  watchDevtools(tab);
  installNavigationGuard(tab, popupUrl => {
    if (popupUrl) browserEvent(browser, tab, "popup_blocked", { url: popupUrl, reason: "popup_policy" });
    tab.epoch++; tab.observation = null; tab.policyViolation = true; contents.stop();
    // The user's own handed-over page is fenced back to them, never closed.
    if (tab.agent) browser.close(tab.id); else controlTab(browser, tab, "user", true);
  });
}
const AUTO_ATTACH = { autoAttach: true, waitForDebuggerOnStart: false, flatten: true };
/** CDP serves only Butler's own automation of a tab; its identity never needs it. */
export function connectDebugger(browser, tab) {
  const contents=tab.view.webContents;
  if (tab.debuggerReady) return;
  if (!contents.debugger.isAttached()) contents.debugger.attach("1.3");
  wireDialogs(browser,tab);
  tab.frameSessions=new Map();tab.frameAttachPromises=new Map();
  contents.debugger.on("message",(_event,method,value,sessionId)=>{
    if (method === "Runtime.bindingCalled") nativeBindingCalled(tab, sessionId, value);
    if (method === "Target.attachedToTarget") void contents.debugger.sendCommand("Target.setAutoAttach", AUTO_ATTACH, value.sessionId).catch(() => {});
    if(method==="Target.attachedToTarget" && value.targetInfo.type==="iframe") {
      const ready=(async()=>{
        await contents.debugger.sendCommand("Page.enable",{},value.sessionId);
        const {frameTree}=await contents.debugger.sendCommand("Page.getFrameTree",{},value.sessionId);
        tab.frameSessions.set(frameTree.frame.id,value.sessionId);
      })();
      tab.frameAttachPromises.set(value.sessionId,ready);void ready.catch(()=>{});
    }
    if(method==="Target.detachedFromTarget") {tab.frameAttachPromises.delete(value.sessionId);for(const [id,session] of tab.frameSessions)if(session===value.sessionId)tab.frameSessions.delete(id);}
  });
  // A view Butler created has no renderer until its first load, and renderer-scoped
  // commands need one. A pop-up's view is already opening its own page. Loads wait
  // for the web identity, so decide only once it is ready: a page queued behind it
  // has started by then and must not be raced by a blank load.
  const renderer = tab.identityReady.then(() => contents.getURL() || contents.isLoading() || tab.opener ? undefined : contents.loadURL("about:blank"));
  tab.debuggerReady = renderer.then(() => contents.debugger.sendCommand("Target.setAutoAttach", AUTO_ATTACH));
  void tab.debuggerReady.then(() => contents.debugger.sendCommand("Emulation.setFocusEmulationEnabled",{enabled:true})).catch(()=>{});
}
/** A user tab uses the whole box. An agent tab fits its page size to the box within the width limits above.
 * A phone's viewport fits at the box's top-left, zoomed no further than the box itself is
 * (1 unless the App lays the slot out at that viewport). */
export function pageBounds(tab, box, hold = false) {
  const phone = tab.phoneViewport;
  if (!phone) {
    if (!tab.agent) return box;
    const width = Math.min(MAX_PAGE_WIDTH, Math.max(MIN_PAGE_WIDTH, box.width));
    const fit = { width, height: Math.max(1, Math.round(box.height * width / box.width)) };
    // A held page keeps its size (see sizeHeld); only the scale follows the box.
    const viewport = hold && tab.bounds?.viewport || fit;
    return { ...box, viewport, scale: box.width / viewport.width };
  }
  const scale = Math.min(Math.max(1, box.scale ?? 1), box.width / phone.width, box.height / phone.height);
  return { ...box, width: Math.round(phone.width * scale), height: Math.round(phone.height * scale), scale };
}
export function emulation(tab) {
  const phone = tab.phoneViewport;
  if (!tab.view || !tab.loaded || !tab.agent && !phone) return;
  const size = phone ?? { ...(tab.bounds?.viewport ?? HIDDEN_PAGE), dpr: tab.bounds?.visible ? 0 : 1 };
  tab.view.webContents.enableDeviceEmulation({ screenPosition: phone ? "mobile" : "desktop",
    screenSize: { width: size.width, height: size.height }, viewSize: { width: size.width, height: size.height },
    deviceScaleFactor: size.dpr, viewPosition: { x: 0, y: 0 }, scale: tab.bounds?.scale ?? 1 });
}
/** Lays the tab out at a phone's page viewport, or (null) at its own metrics again. */
export function setPhoneViewport(browser, tab, viewport) {
  const current = tab.phoneViewport;
  if (tab.popupWindow || !viewport && !current) return;
  if (viewport && current && viewport.width === current.width && viewport.height === current.height && viewport.dpr === current.dpr) return;
  tab.phoneViewport = viewport;
  if (!tab.view || tab.view.webContents.isDestroyed() || tab.closing || browser.disposing) return;
  if (!viewport && !tab.agent) tab.view.webContents.disableDeviceEmulation();
  browser.sync(tab);
  browser.publish();
}
/** A call in flight on the tab, or an open page dialog that stops the page: the page size must not change under it. */
export function sizeHeld(browser, tab) { return Boolean(tab.busy || tab.dialog) || activeCalls(browser, tab); }
/** A new page size reflows the page: earlier observations no longer match it, and the model hears the new size (latest only). */
export function viewportChanged(browser, tab, before) {
  const after = tab.bounds?.viewport;
  if (!before || !after || before.width === after.width && before.height === after.height) return;
  tab.epoch++; tab.observation = null;
  const events = browser.events?.get(tab.owner);
  if (events) browser.events.set(tab.owner, events.filter(event => event.type !== "viewport_changed" || event.tab !== tab.id));
  browserEvent(browser, tab, "viewport_changed", { width: after.width, height: after.height });
}
export function backgroundTab(browser, tab) {
  if (tab.agent) viewedTab(browser, tab, false);
  if (!tab.agent && !tab.driven || !tab.view || tab.attached || tab.status === "crashed") return;
  if (!browser.agentWindow || browser.agentWindow.isDestroyed()) {
    browser.agentWindow = new BrowserWindow({ show: false, width: HIDDEN_PAGE.width, height: HIDDEN_PAGE.height, webPreferences: { sandbox: true, nodeIntegration: false, contextIsolation: true } });
  }
  // A page covered for a moment keeps the pane's size; a page no pane shows returns to the hidden size once nothing holds the size.
  const before = tab.bounds?.viewport, hold = sizeHeld(browser, tab);
  const box = (!tab.agent || browser.inPane(tab)) && tab.slot || { x: 0, y: 0, ...HIDDEN_PAGE, scale: 1, visible: false };
  tab.bounds = pageBounds(tab, box, hold);
  tab.viewportHeld = hold;
  viewportChanged(browser, tab, before);
  attachView(tab, browser.agentWindow, -1, () => {
    tab.view.setBounds({ x: 0, y: 0, width: Math.round(tab.bounds.width), height: Math.round(tab.bounds.height) }); emulation(tab);
  }, () => { if (browser.tabs.get(tab.id) === tab) browser.sync(tab); });
}
function armExpiry(browser, tab) {
  if (!tab.agent || tab.owner === "mine" || tab.userViewed) {clearTimeout(tab.expiry);tab.expiry=null;return;}
  if (tab.expiry) return;
  const remaining=Math.max(0,10*60*1000-(Date.now()-(tab.lastAgentCall ?? Date.now())));
  tab.expiry = setTimeout(() => browser.close(tab.id), remaining);
}
function touch(browser, tab) {
  tab.lastAgentCall=Date.now();clearTimeout(tab.expiry);tab.expiry=null;
  armExpiry(browser,tab);
}
export function viewedTab(browser, tab, visible) {
  tab.viewed = visible;
  if(visible) tab.userViewed=true;
  armExpiry(browser, tab);
}
export async function executeBrowser(browser, frame) {
  if (frame.op?.startsWith("live.")) return browser.phoneLive.execute(frame);
  if (frame.op === "preview.closed") {
    for (const tab of [...browser.tabs.values()]) if (tab.owner === `conversation:${frame.session}` && tab.preview === frame.args.preview_id) browser.close(tab.id);
    return { status: "ok" };
  }
  if (frame.op === "use.started") { startUse(browser, frame); return; }
  if (frame.op === "use.ended") { endUse(browser, frame.args.id, frame.args.abort); return; }
  if (frame.op === "use.given_back") { for (const tab of [...browser.tabs.values()]) if (tab.owner === `conversation:${frame.session}` && tab.holder === "user" && (!frame.tab || tab.id === frame.tab)) controlTab(browser, tab, "agent"); return; }
  if (frame.op === "use.revoked") {
    const tab = browser.tabs.get(frame.tab);
    if (tab?.owner === `conversation:${frame.session}`) { if (tab.agent) browser.close(frame.tab); else controlTab(browser, tab, "user", true); }
    return;
  }
  if (frame.op === "use.signin_revoked") { if (typeof frame.args?.site === "string") revokeSignedInSite(browser, frame.args.site, controlTab); return; }
  if (frame.op === "use.finished") { for (const tab of finishUse(browser, frame.session, frame.turn_id, frame.args?.close_read_tabs === true)) controlTab(browser, tab, "agent"); return; }
  const tracked = ["tab.open", "tab.observe", "tab.read", "tab.zoom", "tab.screenshot", "tab.image_collect", "tab.devtools", "tab.prepare", "tab.act", "tab.dialog", "tab.close", "signin.fill", "pay.inspect", "pay.fill", "autofill.fill"].includes(frame.op);
  // Direct main-only harness calls have no gateway id, but use the same lifetime.
  if (tracked && !frame.id) { frame = { ...frame, id: randomUUID() }; startUse(browser, frame); }
  try { return await executeCall(browser, frame, tracked); }
  finally { if (tracked) endUse(browser, frame.id); }
}
async function executeCall(browser, frame, tracked) {
  const result = tracked && !browser.uses.has(frame.id) ? { status: "unknown", reason: "cancelled" } : await executeFrame(browser, frame);
  if (["input.fields", "input.fill", "signin.save_offer"].includes(frame.op)) return result;
  const count = frame.op === "tab.act" ? frame.args?.steps?.length : 0;
  if (count >= 1 && count <= 10 && !Array.isArray(result.steps) && result.status !== "dialog_pending") {
    const status = result.status === "unknown" ? "unknown" : "not_dispatched";
    result.steps = Array.from({length: count}, (_, index) => ({index, status, reason: result.reason ?? "browser_refused"}));
    if (status === "unknown") result.observe_required = true;
  }
  seenByUser(browser, frame, result);
  return drainEvents(browser, frame, result);
}
/** What the user sees of the call's tab, read from the App's own window state. */
function seenByUser(browser, frame, result) {
  if (!result || typeof result !== "object") return;
  const tab = browser.tabs.get(typeof result.tab === "string" ? result.tab : frame.tab);
  if (tab?.owner !== `conversation:${frame.session}`) return;
  result.seen_by_user = HIDDEN_HOST ? "background" : browser.shown(tab) ? "showing" : "in_pane";
}
async function executeFrame(browser, frame) {
  if (browser.disposing || !browser.enabled()) return { status: "refused", reason: "browsing_disabled" };
  const { op, session, args = {} } = frame;
  if (!/^[a-zA-Z0-9_-]{1,128}$/u.test(session ?? "")) return { status: "refused", reason: "invalid_session" };
  const owner = `conversation:${session}`;
  if (op === "tabs.list") return { tabs: browser.snapshot().tabs.filter(tab => tab.owner === owner).map(({ saveOffer: _offer, agentAt: _at, muted: _muted, ...tab }) => tab) };
  if (op === "owner.closed") {
    for (const tab of [...browser.tabs.values()]) if (tab.owner === owner) browser.close(tab.id);
    browser.events?.delete(owner); return { status: "ok" };
  }
  if (op === "tab.open") return openAgent(browser, frame);
  const tab = browser.tabs.get(frame.tab);
  if (!tab || tab.closeDrain || tab.owner !== owner) return { status: "refused", reason: "not_your_tab" };
  if (INTERACTIONS.has(op)) tab.acted = true;
  if (op === "tab.read") tab.wasRead = true;
  if (op === "tab.selection") return browser.selection.result(tab, session);
  // A loopback page is read where it is: never driven, whoever holds the tab.
  if (op === "tab.devtools" && onLocalPage(tab)) return tab.dialog && args.read === "dom" ? pendingDialog(tab) : devtoolsRead(tab, args);
  if (tab.profile === "signed_in" && !["tab.cancel", "tab.wait", "tab.waiting", "input.fields", "input.fill", "signin.save_offer"].includes(op) && !applySignedInPolicy(tab, args.policy))
    return { status: "not_dispatched", reason: args.policy?.mode === "signed_in" ? "navigation_denied" : "signed_in_unavailable" };
  if (op === "tab.cancel") { if (tab.callId === args.call_id) tab.cancelled = true; return { status: "ok" }; }
  // A durable wait hands the tab to the user (as a sign-in step does) with a sticky hold; only their hand-back resumes it.
  if (op === "tab.wait") {
    if (!tab.dialog) { if (tab.holder === "user") tab.sticky = true; else controlTab(browser, tab, "user", true); }
    tab.waitingTurn = frame.turn_id; tab.waiting = Boolean(tab.dialog) || tab.holder === "user";
    // A tab handed to the user opens in its conversation's browser pane (the renderer's focus request).
    if (tab.holder === "user") browser.focusRequest = tab.id;
    browser.publish();
    return { status: tab.holder === "user" ? "user_control" : "ready", tab: tab.id, epoch: tab.epoch };
  }
  if (op === "tab.waiting") { tab.waitingTurn = frame.turn_id; tab.waiting = Boolean(tab.dialog) || args.value === true; browser.publish(); return { status: "ok" }; }
  if (op === "input.fields") return inputFields(tab);
  if (op === "input.fill") {
    if (tab.profile === "signed_in" && tab.holder === "user" && tab.waiting && tab.view) connectDebugger(browser, tab);
    return fillInputs(browser, tab, args.token);
  }
  if (op === "signin.save_offer") return args.save ? await saveOffer(browser, tab.id) : (clearOffer(tab), browser.publish(), { ok: true });
  if (tab.holder === "user") return { status: "not_dispatched", reason: "user_control" };
  if (op === "tab.close") return requestClose(browser,tab);
  if (op === "tab.dialog") return answerDialog(browser,tab,args,frame.deliverStill);
  if (tab.dialog) return pendingDialog(tab);
  touch(browser, tab);
  browser.pointer.action(tab, frame.pointer);
  if (!tab.view || tab.status === "crashed") return { status: "unknown", reason: "tab_crashed" };
  if (!tab.agent && !tab.driven) {
    tab.policy=args.policy ?? {};
    if (!await guardUrl(tab.url,tab.view.webContents.session,tab.policy)) return {status:"not_dispatched",reason:"navigation_denied"};
    if (!makeAgentRoom(browser, tab)) return {status:"not_dispatched",reason:"tab_budget_exhausted"};
    tab.driven=true;tab.onPointer=(step,target)=>browser.pointer.step(tab,step,target);tab.loaded=!tab.view.webContents.isLoading();
    wireAgentTab(browser,tab);backgroundTab(browser,tab);
    await new Promise(resolve=>setTimeout(resolve,0));
    connectDebugger(browser,tab);emulation(tab);browser.publish();
  }
  if (!browser.uses.has(frame.id)) return { status: "unknown", reason: "cancelled" };
  if (op === "tab.observe") return observeTab(tab, args);
  if (op === "tab.read") return readTab(tab);
  if (op === "tab.devtools") return devtoolsRead(tab, args);
  if (op === "tab.image_collect") return collectImage(tab, args);
  if (op === "tab.screenshot") return screenshotTab(tab, args);
  if (op === "tab.zoom") return zoomTab(tab, args);
  if (op === "tab.prepare") return prepareBatch(tab, args);
  if (op === "signin.fill") return fillSignIn(browser, tab, args, controlTab);
  if (op === "pay.inspect") return inspectPay(browser, tab, args, controlTab);
  if (op === "pay.fill" || op === "autofill.fill") return fillPay(browser, tab, args, controlTab);
  if (op === "tab.act") {
    // Tabs act independently; only a second batch on a tab whose batch still runs is refused.
    if (tab.busy) return { status: "not_dispatched", reason: "browser_busy" };
    tab.busy = true; tab.cancelled = false; tab.callId = frame.call_id; browser.publish();
    try {
      tab.activeAct = actBatch(tab, { ...args, deliveryId: frame.id, deliverStill: frame.deliverStill, deadline_ms: frame.deadline_ms }, session);
      return await tab.activeAct;
    } finally { tab.activeAct = null; tab.busy = false; browser.publish(); }
  }
  return { status: "refused", reason: "unsupported_op" };
}
/** Resolves once the page is parsed, or once a page dialog pauses parsing until it is answered. */
function parsed(tab, url) {
  const contents = tab.view.webContents;
  const loading = loadOutsideNavigation(contents, url);
  const ready = new Promise(resolve => contents.once("dom-ready", resolve));
  const waiters = tab.dialogWaiters ??= new Set();
  let paused;
  const dialog = new Promise(resolve => waiters.add(paused = resolve));
  void loading.catch(() => {});
  return Promise.race([loading, ready, dialog]).finally(() => waiters.delete(paused));
}
/** Ops that act in a page or hand it to the user; a tab with none was only read. */
const INTERACTIONS = new Set(["tab.act", "tab.dialog", "tab.wait", "signin.fill", "pay.inspect", "pay.fill", "autofill.fill"]);
async function openAgent(browser, { session, args, id: callId, turn_id: turn }, source) {
  const signedIn = args.profile === "signed_in" || args.signed_in === true;
  if (signedIn && (args.policy?.mode !== "signed_in" || signedInPlace(args.url, args.policy) !== "granted")) return { status: "refused", reason: "signed_in_unavailable" };
  // The turn's next page replaces a tab it already read and is not using, so its read tabs do not pile up.
  const spent = !source && !args.preview_id && typeof turn === "string" ? [...browser.tabs.values()].find(tab => tab.wasRead && idleReadTab(browser, tab, session, turn)) : undefined;
  if (spent) browser.close(spent.id);
  if (!makeAgentRoom(browser)) return { status: "refused", reason: "tab_budget_exhausted" };
  return openTab(browser, { session, args, callId, signedIn, source, turn });
}
async function openTab(browser, { session, args, callId, signedIn, source, turn }) {
  const id = browser.create({ owner: `conversation:${session}`, url: args.url, preview_id: args.preview_id, agent: true, policy: args.policy, partition: source?.partition, profile: source?.profile ?? (signedIn ? "signed_in" : undefined) }, false);
  const tab = browser.tabs.get(id);
  tab.openedTurn = typeof turn === "string" ? turn : null;
  tab.onPointer=(step,target)=>browser.pointer.step(tab,step,target);
  const use = browser.uses.get(callId);
  bindUse(browser, use, tab);
  browser.materialize(tab); backgroundTab(browser, tab);
  // Attach only after the native host owns the view, as in output checks.
  await new Promise(resolve => setTimeout(resolve, 0));
  connectDebugger(browser,tab);
  if (!await guardUrl(args.url, tab.view.webContents.session, tab.policy)) { browser.close(id); return { status: "refused", reason: "navigation_denied" }; }
  if (callId && browser.uses.get(callId) !== use) { browser.close(id); return { status: "unknown", reason: "cancelled" }; }
  try { await tab.identityReady; await tab.debuggerReady; await parsed(tab, args.url); }
  catch { browser.close(id); return { status: "unknown", reason: "navigation_failed" }; }
  if (callId && browser.uses.get(callId) !== use) { browser.close(id); return { status: "unknown", reason: "cancelled" }; }
  touch(browser, tab);
  browser.publish();
  if (tab.dialog) return pendingDialog(tab);
  return { status: "ok", tab: id, url: tab.url, title: tab.title, epoch: tab.epoch, profile: tab.profile };
}
