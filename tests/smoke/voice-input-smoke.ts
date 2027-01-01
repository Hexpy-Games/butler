import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { getAppCopy } from "../../packages/butler-i18n/src/index.ts";
import { spawnElectron, stopElectronChild } from "../support/electron-child.ts";
import { electronMain } from "../support/electron-main-cdp.ts";
import { electronPage, type ElectronPage } from "../support/electron-page-cdp.ts";
import { closeSettingsWindow, settingsWindowPage } from "../support/electron-settings-window.ts";
import { createNativeAppServer, freePort } from "../support/native-app-server.ts";

const copy = getAppCopy("en-US");
const voice = copy.conversation.voice;
const renderer = resolve("packages/butler-app/client/ui/dist");
const electron = resolve("packages/butler-app/client/electron");
const executable = process.env.BUTLER_SMOKE_ELECTRON_EXECUTABLE;
assert(executable, "Set BUTLER_SMOKE_ELECTRON_EXECUTABLE to the Electron executable");

async function run(executable: string) {
  const scratch = mkdtempSync(join(tmpdir(), "butler-voice-smoke-"));
  const home = join(scratch, "home");
  let gateway: Awaited<ReturnType<typeof createNativeAppServer>> | undefined;
  let child: ReturnType<typeof spawnElectron> | undefined;
  let page: ElectronPage | undefined;
  const audio: Uint8Array[] = [];
  let fail = false;
  const transcript = "transcribed speech";
  const stub = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    async fetch(request) {
      if (request.method === "GET") return new Response("<title>Microphone permission</title>", { headers: { "content-type": "text/html" } });
      const file = (await request.formData()).get("file");
      assert(file instanceof File);
      audio.push(new Uint8Array(await file.arrayBuffer()));
      return fail ? Response.json({}, { status: 401 }) : Response.json({ text: transcript });
    },
  });

  try {
    mkdirSync(home);
    gateway = await createNativeAppServer({ uiRoot: renderer });
    const debug = await freePort();
    const inspector = await freePort();
    await gateway.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "en", multiline_send_behavior: "enter_send_shift_enter_newline" }) });
    const first = await gateway.api<{ session: { id: string } }>("/sessions", { method: "POST", body: JSON.stringify({ kind: "chat", title: "First draft" }) });
    const second = await gateway.api<{ session: { id: string } }>("/sessions", { method: "POST", body: JSON.stringify({ kind: "chat", title: "Second draft" }) });

    child = spawnElectron(executable, [
      `--remote-debugging-port=${debug}`, `--inspect=${inspector}`, "--use-fake-device-for-media-stream", electron,
    ], { env: { ...process.env, HOME: home, BUTLER_HOME: home, BUTLER_DATA: gateway.butlerData,
      BUTLER_APP_ELECTRON_USER_DATA_DIR: join(scratch, "profile"), BUTLER_APP_UI_URL: "",
      BUTLER_APP_RENDERER_DIST: renderer, BUTLER_APP_SERVER_URL: gateway.url, BUTLER_APP_SERVER_PORT: String(gateway.port),
      BUTLER_APP_DISABLE_SHELL_REGISTRATION: "1", BUTLER_E2E_TIER: "stub",
    } });

    page = await electronPage(debug);
    await page.waitForFunction(() => Reflect.has(window, "butlerApp"));
    const electronModule = `process.getBuiltinModule("module").createRequire(${JSON.stringify(join(electron, "package.json"))})("electron")`;
    if (process.platform === "darwin") {
      await electronMain(inspector, `${electronModule}.systemPreferences.getMediaAccessStatus = () => "granted"`);
    }

    const firstRow = `[data-tree-item="s:${first.session.id}"] [data-test-class~="tree-row"]`;
    await page.waitForFunction(selector => Boolean(document.querySelector(selector)), firstRow);
    await page.clickSelector(firstRow);
    await openComposer(page);
    await page.waitForFunction(label => Boolean(document.querySelector(`button[aria-label="${label}"]:not(:disabled)`)?.getBoundingClientRect().width), voice.input);
    await page.clickRole("button", voice.input);
    await page.waitForFunction(({ input, downloads }) => {
      const mic = document.querySelector(`button[aria-label="${input}"]`);
      const composer = mic?.closest('[data-test-class="composer-card"]')?.getBoundingClientRect();
      const micBox = mic?.getBoundingClientRect();
      const popover = document.querySelector('[data-slot="popover-content"][data-state="open"]');
      const box = popover?.getBoundingClientRect();
      const download = [...popover?.querySelectorAll("button") ?? []].find(button => downloads.includes(button.textContent?.trim() ?? ""));
      if (!download || getComputedStyle(download).visibility !== "visible") return false;
      const downloadBox = download.getBoundingClientRect();
      return downloadBox.width > 0 && downloadBox.height > 0
        && box && composer && micBox && box.top < composer.top && box.bottom <= micBox.top
        && box.left >= 0 && box.right <= innerWidth && box.left < micBox.right && box.right > micBox.left;
    }, { input: voice.input, downloads: [voice.download(574), voice.download(190)] });
    await page.press("Escape");
    await page.waitForFunction(() => !document.querySelector('[data-slot="popover-content"][data-state="open"]'));

    const added = await gateway.api<{ registered: string[] }>("/settings/voice/custom", { method: "POST", body: JSON.stringify({
      display_name: "Smoke transcription", api_base_url: new URL("/v1", stub.url).href, model_id: "smoke-voice",
    }) });
    await gateway.api("/settings/voice", { method: "PUT", body: JSON.stringify({ model_ref: added.registered[0] }) });
    await verifyDrafts(page, debug, first.session.id, second.session.id, transcript, audio, value => { fail = value; });
    assert.equal((await gateway.api<{ messages: unknown[] }>(`/session-view?session_id=${first.session.id}`)).messages.length, 0);
    assert.equal((await gateway.api<{ messages: unknown[] }>(`/session-view?session_id=${second.session.id}`)).messages.length, 0);

    await page.clickRole("button", copy.sidebar.settings);
    const settings = await settingsWindowPage(debug);
    await settings.waitForFunction(() => Boolean(document.querySelector('[data-test-class="settings-navigation-scroll"]')));
    await settings.clickRole("button", copy.settings.sections.models);
    const voiceSelect = '[data-settings-section-id="voice"] [role="combobox"]:not(:disabled)';
    await settings.waitForFunction(selector => Boolean(document.querySelector(selector)), voiceSelect);
    await settings.clickSelector(voiceSelect);
    await settings.clickRole("option", voice.off);
    await settings.waitForFunction(({ selector, label }) => document.querySelector(selector)?.textContent?.trim() === label,
      { selector: voiceSelect, label: voice.off });
    await closeSettingsWindow(debug, settings);
    await page.waitForFunction(label => !document.querySelector(`button[aria-label="${label}"]`), voice.input);
    await openComposer(page);
    assert.equal(await page.expression(`Boolean(document.querySelector(${JSON.stringify(`button[aria-label="${voice.input}"]`)}))`), false);

    const refused = (constraints: MediaStreamConstraints) => `navigator.mediaDevices.getUserMedia(${JSON.stringify(constraints)})`
      + '.then(stream => { stream.getTracks().forEach(track => track.stop()); return "granted"; }, error => error.name)';
    assert.equal(await page.expression(refused({ video: true })), "NotAllowedError");

    const url = new URL("/media-permission", stub.url).href;
    await page.expression('window.butlerBrowser.call("open")');
    await page.expression(`window.butlerBrowser.call("create", {url:${JSON.stringify(url)},profile:"signed_out"})`);
    const contents = `${electronModule}.webContents`;
    await page.waitForFunction(async expected => {
      const bridge = Reflect.get(window, "butlerBrowser") as { call: (op: string) => Promise<{ tabs: { url: string; title: string }[] }> };
      const state = await bridge.call("state");
      return state.tabs.some(tab => tab.url === expected && tab.title === "Microphone permission");
    }, url);
    assert.equal(await electronMain(inspector, `${contents}.getAllWebContents().find(contents => contents.getURL() === ${JSON.stringify(url)}).executeJavaScript(${JSON.stringify(refused({ audio: true }))})`),
      "NotAllowedError");
    console.log("PASS voice input smoke");
  } finally {
    page?.close();
    try { if (child) await stopElectronChild(child); }
    finally {
      try { await gateway?.stop(); }
      finally { stub.stop(true); rmSync(scratch, { recursive: true, force: true }); }
    }
  }
}

async function openComposer(page: ElectronPage) {
  const editor = '[contenteditable="true"]';
  const compact = '[data-slot="composer-compact-preview"]';
  const hit = (selector: string) => page.waitForFunction(target => {
    const node = document.querySelector(target), box = node?.getBoundingClientRect();
    return Boolean(box?.width && node!.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)));
  }, selector);
  if (await page.expression<boolean>(`Boolean(document.querySelector('${compact}')?.getBoundingClientRect().width)`)) {
    await hit(compact);
    await page.clickSelector(compact);
  }
  await hit(editor);
  await page.clickSelector(editor);
  await page.waitForFunction(target => document.activeElement === document.querySelector(target), editor);
}

async function verifyDrafts(page: ElectronPage, debug: number, first: string, second: string, transcript: string, audio: Uint8Array[], setFailure: (fail: boolean) => void) {
  const editor = '[contenteditable="true"]';
  const select = (id: string) => page.clickSelector(`[data-tree-item="s:${id}"] [data-test-class~="tree-row"]`);
  const expectDraft = (text: string) => page.waitForFunction(expected =>
    document.querySelector('[contenteditable="true"]')?.textContent === expected, text);
  const start = async () => {
    await openComposer(page);
    await page.waitForFunction(label => Boolean(document.querySelector(`button[aria-label="${label}"]:not(:disabled)`)?.getBoundingClientRect().width), voice.input);
    await page.clickRole("button", voice.input);
    await page.waitForFunction(() => (Reflect.get(window, "voiceSmokeTracks") as MediaStreamTrack[]).some(track => track.readyState === "live"));
    await page.waitForFunction(label => [...document.querySelectorAll('[role="status"]')].some(node => node.textContent === label), voice.recording);
    await Bun.sleep(1300);
    assert.equal(await page.expression(`document.querySelector('${editor}')?.closest('[data-expanded]')?.getAttribute('data-expanded')`), "true");
  };
  await page.evaluate(() => {
    const devices = navigator.mediaDevices;
    const getUserMedia = devices.getUserMedia.bind(devices);
    const tracks: MediaStreamTrack[] = [];
    Object.assign(window, { voiceSmokeTracks: tracks });
    devices.getUserMedia = async constraints => {
      const stream = await getUserMedia(constraints);
      tracks.push(...stream.getTracks());
      return stream;
    };
  });
  await page.waitForFunction(id => Boolean(document.querySelector(`[data-tree-item="s:${id}"]`)), first);
  await select(first);
  await openComposer(page);
  await page.insertText("Existing draft");
  await start();
  await page.waitForFunction(() => {
    const canvas = document.querySelector<HTMLCanvasElement>('[data-test-class="composer-card"] canvas');
    if (!canvas?.width || canvas.height < 4) return false;
    return canvas.getContext("2d")?.getImageData(0, 0, canvas.width, Math.floor(canvas.height / 4))
      .data.some((value, index) => index % 4 === 3 && value > 0) ?? false;
  });
  await openComposer(page);
  await page.press("Enter");
  assert.equal(await page.expression('voiceSmokeTracks.some(track => track.readyState === "live")'), true);
  await page.clickRole("button", voice.done);
  await expectDraft(`Existing draft ${transcript}`);

  await start();
  await page.clickRole("button", copy.common.cancel);
  await expectDraft(`Existing draft ${transcript}`);
  assert.equal(await page.expression('voiceSmokeTracks.some(track => track.readyState === "live")'), false);
  assert.equal(audio.length, 1);

  await start();
  await page.clickRole("button", copy.sidebar.settings);
  const settings = await settingsWindowPage(debug);
  await page.waitForFunction(() => !(Reflect.get(window, "voiceSmokeTracks") as MediaStreamTrack[]).some(track => track.readyState === "live"));
  await closeSettingsWindow(debug, settings);
  await openComposer(page);
  await expectDraft(`Existing draft ${transcript} ${transcript}`);

  await start();
  await select(second);
  await expectDraft("");
  await page.waitForFunction(async ({ first, transcript }) => {
    const app = Reflect.get(window, "butlerApp") as { readCachedComposerDraft: (input: { sessionId: string }) => Promise<{ text: string } | null> };
    const result = await app.readCachedComposerDraft({ sessionId: first });
    return result?.text === `Existing draft ${transcript} ${transcript} ${transcript}`;
  }, { first, transcript });
  await expectDraft("");

  const fail = async () => {
    await start();
    await page.clickRole("button", voice.done);
    await page.waitForFunction(label => [...document.querySelectorAll('[role="status"]')].some(node => node.textContent === label), voice.keyRejected);
  };
  setFailure(true);
  await fail();
  await page.clickRole("button", copy.common.cancel);
  await expectDraft("");
  assert.equal(audio.length, 4);

  await fail();
  setFailure(false);
  await page.clickRole("button", voice.retry);
  await expectDraft(transcript);
  assert.equal(audio.length, 6);
  assert.deepEqual(audio[4], audio[5]);
}

await run(executable);
