import { scaledWindowButtonPosition } from "./butler-platform/text-size.mjs";

const size = { width: 820, height: 640 };
const minimum = [780, 480];
const buttons = { x: 18, y: 17 };
/** Browser operations 설정 › 브라우저 needs; the rest stay with the main window. */
const browserOperations = new Set(["clear-site-data", "signout", "open-external-signin"]);

/**
 * The settings window: a child of the main window that holds it while open.
 * The main window can't take focus, close or minimize until settings close,
 * and its page is inert (`butler:settings-window-state`).
 */
export function createSettingsWindow({ ipcMain, BrowserWindow, getMain, isAppSender, options, zoom, prepare, url, openExternal, onHold }) {
  let win = null;
  let request = null;
  const alive = value => value && !value.isDestroyed();
  const giveFocusBack = () => { if (alive(win) && win.isVisible()) win.focus(); };

  function hold(main, held) {
    if (!alive(main)) return;
    main.setClosable(!held);
    main.setMinimizable(!held);
    main.setMaximizable(!held);
    main.removeListener("focus", giveFocusBack);
    if (held) main.on("focus", giveFocusBack);
    main.webContents.send("butler:settings-window-state", held);
    onHold(held);
  }

  async function open(next) {
    request = next;
    if (alive(win)) {
      win.webContents.send("butler:settings-window-request", next);
      win.focus();
      return;
    }
    const main = getMain();
    if (!alive(main)) return;
    const factor = zoom();
    const width = Math.ceil(size.width * factor), height = Math.ceil(size.height * factor);
    const around = main.getBounds();
    const child = win = new BrowserWindow({
      ...options(),
      show: false,
      parent: main,
      modal: process.platform !== "darwin", // on macOS a modal child is a sheet that cannot move
      width, height,
      x: Math.round(around.x + (around.width - width) / 2),
      y: Math.max(around.y, Math.round(around.y + (around.height - height) / 2)),
      trafficLightPosition: scaledWindowButtonPosition(factor, buttons),
      minimizable: false,
      maximizable: false,
      fullscreenable: false,
    });
    prepare(child, { minimum, buttons, scaled: true });
    child.webContents.setWindowOpenHandler(({ url: target }) => { openExternal(target); return { action: "deny" }; });
    // A dead page draws no close button, and the main window would stay held.
    child.webContents.once("render-process-gone", () => { if (alive(child)) child.destroy(); });
    child.once("ready-to-show", () => { hold(main, true); child.show(); });
    child.once("closed", () => {
      if (win === child) win = null;
      hold(main, false);
      if (alive(main) && main.isVisible()) main.focus();
    });
    const address = new URL(url());
    address.searchParams.set("window", "settings");
    await child.loadURL(address.toString());
  }

  const fromSettings = event => alive(win) && event.sender === win.webContents;
  ipcMain.handle("butler:settings-window-open", async (event, next) => {
    if (!isAppSender(event)) return { ok: false };
    await open(next && typeof next === "object" ? next : {});
    return { ok: true };
  });
  // A main page that reloads behind open settings asks whether it is still held.
  ipcMain.handle("butler:settings-window-held", () => alive(win) && win.isVisible());
  ipcMain.handle("butler:settings-window-request", event => fromSettings(event) ? request : null);
  // Web pages opened from settings go to the user's browser: Butler's is in the held window.
  ipcMain.on("butler-app:link", (event, op, value) => { if (fromSettings(event) && op !== "menu") openExternal(value); });
  /** A link out of settings: the main window goes there and settings close. */
  ipcMain.handle("butler:settings-window-leave", (event, place) => {
    if (!fromSettings(event)) return;
    if (place && alive(getMain())) getMain().webContents.send("butler:settings-window-left", place);
    win.close();
  });

  return {
    /** Quitting must not stop at the held main window: macOS refuses to close a window that isn't closable. */
    release: () => { hold(getMain(), false); if (alive(win)) win.destroy(); },
    /** Brings the open window forward as it is; false when settings are closed. */
    focus: () => { if (!alive(win)) return false; win.focus(); return true; },
    owns: contents => alive(win) && contents === win.webContents,
    allowsBrowser: (event, op) => fromSettings(event) && event.senderFrame === event.sender.mainFrame && browserOperations.has(op),
    send: (channel, ...values) => { if (alive(win)) win.webContents.send(channel, ...values); },
  };
}
