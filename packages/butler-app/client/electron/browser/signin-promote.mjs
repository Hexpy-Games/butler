import { session } from "electron";
import { connectDebugger } from "./agent.mjs";

export function promotable(tab, holder) {
  return holder === "agent" && tab.holder === "user" && tab.profile === "signed_out" && tab.agent && tab.signinSites?.size > 0;
}

export async function promoteSignedIn(browser, tab) {
  const sites = [...tab.signinSites];
  tab.signinSites = null; tab.promoting = true;
  try {
    const here = (await browser.signInOfferWanted({ origin: tab.url }))?.site;
    if (typeof here === "string") sites.push(here);
    const from = tab.session, to = session.fromPartition("persist:butler-web");
    const moved = [];
    for (const site of sites) {
      for (const cookie of await from.cookies.get({ domain: site })) {
        const url = `http${cookie.secure ? "s" : ""}://${cookie.domain.replace(/^\./u, "")}${cookie.path}`;
        await to.cookies.set({
          url, name: cookie.name, value: cookie.value, domain: cookie.hostOnly ? undefined : cookie.domain,
          path: cookie.path, secure: cookie.secure, httpOnly: cookie.httpOnly, sameSite: cookie.sameSite, expirationDate: cookie.expirationDate,
        });
        moved.push([url, cookie.name]);
      }
    }
    await reprofileTab(browser, tab);
    for (const [url, name] of moved) await from.cookies.remove(url, name).catch(() => {});
  } catch {
    // Hand-back still proceeds. Keep any cookies already copied and the current profile.
  } finally { tab.promoting = false; }
}

export function dropTemporaryPartition(browser, partition, profileSession) {
  if ([...browser.tabs.values()].some(item => item.partition === partition)) return;
  if (profileSession) { void profileSession.clearStorageData(); void profileSession.clearCache(); }
  for (const [owner, value] of browser.conversationPartitions) if (value === partition) browser.conversationPartitions.delete(owner);
  browser.profiles.delete(partition);
}

async function reprofileTab(browser, tab) {
  const url = tab.url, old = tab.view, oldPartition = tab.partition, oldSession = tab.session;
  // Tear the old view down as close() does: out of its window before its contents go, and
  // its destroyed listeners must not close the tab itself.
  tab.closing = true;
  browser.detach(tab);
  if (old && !old.webContents.isDestroyed()) await new Promise(resolve => {
    old.webContents.once("destroyed", resolve);
    old.webContents.close({ waitForBeforeUnload: false });
  });
  tab.closing = false;
  tab.view = null; tab.wired = false; tab.session = null; tab.debuggerReady = null; tab.identityReady = null;
  tab.profile = "signed_in"; tab.partition = "persist:butler-web"; tab.policy = {}; tab.epoch++; tab.observation = null;
  dropTemporaryPartition(browser, oldPartition, oldSession);
  browser.materialize(tab);
  if (tab.agent) {
    await new Promise(resolve => setTimeout(resolve, 0));
    connectDebugger(browser, tab);
  }
  await tab.identityReady;
  await tab.debuggerReady;
  await tab.view.webContents.loadURL(url).catch(() => {});
  browser.sync(tab);
  browser.publish();
}
