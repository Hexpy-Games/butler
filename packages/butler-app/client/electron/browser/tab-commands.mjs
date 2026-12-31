import { requestClose } from "./dialogs.mjs";
import { tabInUse } from "./usage.mjs";

export function duplicateTab(browser, id) {
  const tab = browser.tabs.get(id);
  if (!tab?.url || tab.popup) throw new Error("invalid_tab");
  const { owner, profile, partition, policy, preview, url } = tab;
  return newTabBeside(browser, id, { owner, profile, partition, policy, preview_id: preview, url });
}

export function newTabBeside(browser, id, input = {}) {
  const tab = browser.tabs.get(id);
  if (!tab || tab.popup) throw new Error("unknown_tab");
  const index = [...browser.tabs.values()].filter(item => item.owner === tab.owner).indexOf(tab);
  const created = browser.create({ ...input, owner: tab.owner }, false);
  browser.move({ tabId: created, toGroupId: tab.owner, index: index + 1 });
  browser.tabs.get(created).takesFocus = Boolean(input.url);
  browser.activate(created);
  return created;
}

export function setUserMuted(browser, id, value) {
  const tab = browser.tabs.get(id);
  if (!tab?.url || tab.popup || typeof value !== "boolean") throw new Error("invalid_mute");
  tab.userMuted = value;
  tab.muted = false;
  if (tab.view && !tab.view.webContents.isDestroyed()) tab.view.webContents.setAudioMuted(value);
  browser.publish();
}

export async function closeTabs(browser, id, mode) {
  const tab = browser.tabs.get(id);
  if (!tab || tab.popup || !["others", "right"].includes(mode)) throw new Error("invalid_close");
  const peers = [...browser.tabs.values()].filter(item => item.owner === tab.owner && !item.popup);
  const targets = (mode === "right" ? peers.slice(peers.indexOf(tab) + 1) : peers.filter(item => item !== tab))
    .filter(item => !item.busy && !tabInUse(browser, item));
  if (targets.some(item => item.id === browser.activeId)) browser.activate(id);
  for (const target of targets) {
    if (browser.tabs.get(target.id) === target && target.owner === tab.owner && !target.busy && !tabInUse(browser, target)) {
      await closeByUser(browser, target.id);
    }
  }
}

export async function closeByUser(browser, id) {
  const tab = browser.tabs.get(id);
  if (!tab) throw new Error("unknown_tab");
  if (tab.closedByUser || tab.closeRequested || tab.closing) return;
  tab.closedByUser = true;
  const result = await requestClose(browser, tab);
  if (result.status !== "ok" && !(result.status === "dialog_pending" && tab.dialog?.type === "beforeunload")) tab.closedByUser = false;
  return result;
}

export function rememberClosed(browser, tab) {
  if (!tab.closedByUser || !tab.url || tab.popup) return;
  const { url, owner, profile, policy } = tab;
  const index = [...browser.tabs.values()].filter(item => item.owner === owner).indexOf(tab);
  browser.closedTabs.unshift({ url, owner, profile, policy, index, preview_id: tab.preview });
  if (browser.closedTabs.length > 25) browser.closedTabs.pop();
}

export function reopenTab(browser, owner) {
  if (owner !== "mine" && !/^conversation:[a-zA-Z0-9_-]{1,128}$/u.test(owner ?? "")) throw new Error("invalid_owner");
  const index = browser.closedTabs.findIndex(tab => tab.owner === owner);
  if (index < 0) return;
  const closed = browser.closedTabs[index];
  const id = browser.create(closed, false);
  browser.closedTabs.splice(index, 1);
  browser.move({ tabId: id, toGroupId: owner, index: closed.index });
  browser.tabs.get(id).takesFocus = true;
  browser.activate(id);
  return id;
}
