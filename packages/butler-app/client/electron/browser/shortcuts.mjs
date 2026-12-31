import { isCommandModifier, isHistoryShortcut } from "../butler-platform/browser-shortcuts.mjs";
import { closeByUser, reopenTab } from "./tab-commands.mjs";
import { tabInUse } from "./usage.mjs";
import { askPrint } from "./user-dialogs.mjs";

export function browserShortcut(browser, input, nativePage, source) {
  // Whoever types after navigating keeps the keyboard where they type.
  const active = source ?? browser.tabs.get(browser.activeId);
  if (active && input.type === "keyDown") active.takesFocus = false;
  if (isHistoryShortcut(input)) { browser.getWindow()?.webContents.focus(); browser.getWindow()?.webContents.send("butler-browser:history"); return true; }
  if ((!browser.areaVisible && !source?.popupWindow) || input.type !== "keyDown") return false;
  const command = input.meta || input.control;
  const platformCommand = isCommandModifier(input);
  const key = input.key.toLowerCase();
  if (!source?.popupWindow) {
    if (browser.selection.shortcut(input)) return true;
    if (!nativePage && !browser.keyboardFocused) return false;
    if (input.key === "Escape" && active?.picking) { browser.selection.mode(browser.activeId, false); return true; }
    if (active?.picking && ["ArrowUp", "ArrowDown"].includes(input.key) && !command && !input.alt) {
      browser.selection.step(active, input.key === "ArrowUp" ? 1 : -1); return true;
    }
  } else if (!command || !["r", "p", "[", "]"].includes(key)) return false;
  if (command && key === "l") {
    browser.getWindow()?.webContents.focus(); browser.getWindow()?.webContents.send("butler-browser:address");
  } else if ((input.shift ? platformCommand : command) && key === "t") {
    if (browser.enabled()) { if (input.shift) reopenTab(browser, browser.areaOwner); else browser.create({ owner: browser.areaOwner }); }
  } else if (platformCommand && key === "r") {
    if (active?.url && !active.busy && !tabInUse(browser, active)) browser.commandTab("reload", active.id);
  } else if (platformCommand && key === "p") {
    if (active?.url && !active.dialog && !active.busy && !tabInUse(browser, active) && browser.pointer.acceptInput(active, true)) askPrint(browser, active, active.view.webContents.getURL());
  } else if (command && key === "w") { if (active) void closeByUser(browser, active.id); }
  else if ((input.alt && ["arrowleft", "arrowright"].includes(key)) || (command && ["[", "]"].includes(key))) {
    if (browser.enabled() && active) browser.commandTab(key === "arrowleft" || key === "[" ? "back" : "forward", active.id);
  } else return false;
  return true;
}
