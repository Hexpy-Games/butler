import { clipboard } from "electron";
import { randomUUID } from "node:crypto";
import { defaultBrowserName } from "../butler-platform/default-browser.mjs";
import { menuPoint, popupMenu } from "../butler-platform/menu-placement.mjs";
import { nativeContextMenuCopy } from "../i18n/native-context-menu.mjs";
import { openExternalLink, openLink } from "./links.mjs";
import { pageMenuItems } from "./page-menu-items.mjs";
import { loopbackUrl, searchUrl, webUrl } from "./policy.mjs";
import { tabInUse } from "./usage.mjs";
import { askPrint } from "./user-dialogs.mjs";

const editCommands = ["undo", "redo", "cut", "copy", "paste", "pasteAndMatchStyle", "selectAll"];
const attachedCommands = [...editCommands, "copy-image", "attach-view", "attach-image", "inspect", "quote"];

export async function openPageMenu(browser, tab, params) {
  const contents = tab.view?.webContents;
  const win = tab.popupWindow ?? browser.getWindow();
  if (browser.held && !tab.popupWindow) return;
  if (!contents || contents.isDestroyed() || !win || win.isDestroyed() || tab.attached !== win ||
      !tab.view.getVisible() || tab.dialog || tab.busy || tabInUse(browser, tab)) return;
  const point = menuPoint(contents, params, tab.view.getBounds());
  if (!point) return;
  closePageMenu(browser);
  const id = randomUUID(), owner = tab.owner;
  const release = browser.nativeCover();
  const menu = { id, tab, win, owner, contents, params, release, url: params.pageURL, title: (tab.title ?? "").slice(0, 300).toWellFormed() };
  browser.pageMenu = menu;
  try {
    const [language] = await Promise.all([browser.getLanguage(), browser.capture(tab)]);
    if (browser.pageMenu !== menu) return;
    if (browser.tabs.get(tab.id) !== tab || tab.owner !== owner || tab.view?.webContents !== contents ||
        contents.isDestroyed() || win.isDestroyed() || tab.busy || tabInUse(browser, tab)) {
      closePageMenu(browser, id);
      return;
    }
    browser.detach(tab);
    const items = pageMenuItems(menu, params, nativeContextMenuCopy(language), defaultBrowserName(language));
    menu.items = items.map(item => item.needsChat && !browser.pageMenuHasChat ? { ...item, enabled: false } : item);
    if (tab.popupWindow) {
      await popupMenu(win, menu.items.map(item => item.separator ? { type: "separator" } : {
        label: item.label, enabled: item.enabled, registerAccelerator: false,
        accelerator: item.shortcut?.replace("⇧⌘", "Shift+Command+").replace("⌘", "Command+"),
        click: () => { void runPageMenu(browser, id, item.id); },
      }), point, () => closePageMenu(browser, id, true), native => {
        if (browser.pageMenu !== menu) return false;
        if (browser.tabs.get(tab.id) !== tab || tab.owner !== owner || tab.view?.webContents !== contents ||
            tab.busy || tabInUse(browser, tab)) { closePageMenu(browser, id); return false; }
        menu.native = native;
        return true;
      });
    } else {
      const zoom = win.webContents.getZoomFactor();
      menu.snapshot = { id, tab: tab.id, x: point.x / zoom, y: point.y / zoom, items: menu.items };
      win.webContents.focus();
      browser.publish();
    }
  } catch { closePageMenu(browser, id); }
}

export function closePageMenu(browser, menuId, restoreFocus = false) {
  const menu = browser.pageMenu;
  if (!menu || (menuId !== undefined && menu.id !== menuId)) return;
  browser.pageMenu = null;
  if (restoreFocus) menu.tab.takesFocus = true;
  if (menu.native && !menu.win.isDestroyed()) menu.native.closePopup(menu.win);
  menu.release();
}

/** Settings hold the main window: its page cannot answer a menu drawn in it. */
export function holdBrowser(browser, held) {
  browser.held = held;
  if (held && !browser.pageMenu?.tab.popupWindow) closePageMenu(browser);
}

export async function runPageMenu(browser, menuId, itemId) {
  const menu = browser.pageMenu;
  if (!menu || menu.id !== menuId) return;
  const item = menu.items?.find(item => item.id === itemId);
  if (!item?.enabled || item.needsChat && !browser.pageMenuHasChat) return;
  const { tab, params, contents, win, owner } = menu;
  if (browser.tabs.get(tab.id) !== tab || tab.owner !== owner || tab.view?.webContents !== contents ||
      contents.isDestroyed() || tab.busy || tabInUse(browser, tab) || !browser.pointer.acceptInput(tab, true) || tab.holder !== "user") return;
  const current = () => browser.tabs.get(tab.id) === tab && tab.owner === owner && tab.view?.webContents === contents &&
    !contents.isDestroyed() && !tab.busy && !tabInUse(browser, tab) && (tab.popupWindow || browser.areaVisible && browser.activeId === tab.id);
  let attached;
  if (attachedCommands.includes(itemId)) {
    attached = new Promise(resolve => {
      const finish = value => {
        clearTimeout(timer);
        if (tab.pageMenuAttached === ready) tab.pageMenuAttached = null;
        resolve(value);
      };
      const ready = () => { if (tab.attached === win && tab.view?.getVisible()) finish(true); };
      const timer = setTimeout(() => finish(false), 2000);
      tab.pageMenuAttached = ready;
    });
  }
  closePageMenu(browser, menuId, true);
  try {
    const ready = !attached || await attached;
    if (!current()) return;
    if (!ready) throw new Error("page_not_attached");
    if (editCommands.includes(itemId)) { contents.focus(); contents[itemId](); }
    else if (itemId === "open-link") await openLink(browser, params.linkURL, tab);
    else if (itemId === "external-link") await openExternalLink(params.linkURL);
    else if (itemId === "copy-link") clipboard.writeText(webUrl(params.linkURL));
    else if (itemId === "download-link") contents.downloadURL(webUrl(params.linkURL));
    else if (itemId === "open-source") await openLink(browser, params.srcURL, tab);
    else if (itemId === "save-source") contents.downloadURL(webUrl(params.srcURL) ?? params.srcURL);
    else if (itemId === "copy-source") clipboard.writeText(webUrl(params.srcURL));
    else if (itemId === "copy-image") contents.copyImageAt(params.x, params.y);
    else if (itemId === "search") await openLink(browser, searchUrl(Array.from(params.selectionText).slice(0, 500).join("")), tab);
    else if (["back", "forward", "reload"].includes(itemId)) browser.commandTab(itemId, tab.id);
    else if (itemId === "external-page") await openExternalLink(tab.url);
    else if (itemId === "print") askPrint(browser, tab, contents.getURL());
    else if (itemId === "inspect" && loopbackUrl(contents.getURL())) {
      contents.openDevTools({ mode: "detach" });
      contents.inspectElement(params.x, params.y);
    } else if (itemId === "quote") {
      browser.getWindow()?.webContents.send("butler-browser:selection-action", {
        op: "quote", elements: [], quote: { url: menu.url, title: menu.title, text: params.selectionText },
      });
    } else if (item.needsChat) {
      const scale = tab.bounds?.scale ?? 1;
      const { width, height } = tab.view.getBounds();
      const capture = itemId === "attach-image"
        ? await browser.selection.hit(tab, { x: params.x, y: params.y })
        : await browser.selection.captureArea(tab, { x: 0, y: 0, width: width / scale, height: height / scale });
      if (!current() || !browser.pageMenuHasChat) return;
      if (!capture) throw new Error("capture_unavailable");
      const { elements } = browser.selection.result(tab, tab.owner.slice(13), [capture]).untrusted_content;
      browser.getWindow()?.webContents.send("butler-browser:selection-action", { op: "attach", elements });
    }
  } catch {
    browser.getWindow()?.webContents.send("butler-browser:selection-action", { op: "failed", elements: [] });
  }
}
