/** Settings as the App's second window: how it opens, what works from it, and how it lets the App go. */
import { strict as assert } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { browserAgentApp, waitBrowser } from "../support/browser-agent-app";
import { closeSettingsWindow, settingsWindowPage } from "../support/electron-settings-window";
const evidence = process.env.BUTLER_BROWSER_EVIDENCE!; assert.ok(evidence); mkdirSync(evidence, { recursive: true });
const app = await browserAgentApp(evidence, () => null);
const electron = `process.getBuiltinModule('module').createRequire(${JSON.stringify(join(process.cwd(), "packages/butler-app/client/electron/package.json"))})('electron')`;
const held = () => app.page.expression<boolean>("document.body.inert");
const command = () => app.main(`(()=>{ const find=items=>items.flatMap(item=>[item,...find(item.submenu?.items??[])]);
  find(${electron}.Menu.getApplicationMenu().items).find(item=>/\\+,$/.test(item.accelerator??'')).click(); })()`);
try {
  await waitBrowser(() => app.page.expression("Boolean(document.querySelector('[data-test-class=\"rail-butler\"]'))"), "workspace shown");
  // The menu command opens the window once and holds the main one, across a reload of its page.
  await command();
  let settings = await settingsWindowPage(app.debug);
  await waitBrowser(() => settings.expression("Boolean(document.querySelector('[data-test-class~=settings-window]'))"), "settings page shown");
  await waitBrowser(held, "main page is inert");
  assert.equal(await app.main(`${app.win}.isClosable()`), false);
  await command();
  assert.equal(await app.main(`${electron}.BrowserWindow.getAllWindows().filter(w=>w.webContents.getURL().includes('window=settings')).length`), 1);
  await app.page.reload();
  await waitBrowser(held, "a reloaded main page is still inert");
  // Files saved from settings reach the save dialog.
  await app.main(`(()=>{ globalThis.saveDialogs=0; ${electron}.dialog.showSaveDialog=async()=>{ saveDialogs++; return {canceled:true}; }; })()`);
  assert.deepEqual(await settings.expression("window.butlerApp.exportLogs({})"), { saved: false });
  assert.deepEqual(await settings.expression("window.butlerApp.exportDocument({format:'markdown',content:'key',name:'key.txt'})"), { saved: false });
  assert.equal(await app.main("saveDialogs"), 2);
  // Closed to the menu bar: the same command brings the main window back with settings over it.
  await closeSettingsWindow(app.debug, settings);
  await waitBrowser(async () => !await held(), "main window answers again");
  await app.main(`${app.win}.close()`);
  await waitBrowser(async () => !await app.main(`${app.win}.isVisible()`), "main window hidden");
  await command();
  settings = await settingsWindowPage(app.debug);
  await waitBrowser(() => settings.expression("Boolean(document.querySelector('[data-test-class~=settings-window]'))"), "settings after reopening the main window");
  assert.equal(await app.main(`${app.win}.isVisible()`), true);
  settings.close();
  // An update quits past the held window: before-quit comes only after every window has closed.
  await app.main(`void ${electron}.autoUpdater.emit('before-quit-for-update')`);
  assert.equal(await app.main(`${app.win}.isClosable()`), true);
  assert.equal(await app.main(`${electron}.BrowserWindow.getAllWindows().some(w=>w.webContents.getURL().includes('window=settings'))`), false);
  writeFileSync(join(evidence, "result.json"), JSON.stringify({ ok: true }));
} finally { await app.stop(); }
