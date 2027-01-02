import { smokeCapture } from "./smoke-capture.ts";
import { spawnElectron, stopElectronChild } from "./electron-child";
/** Isolated real App driver; main inspector is the existing smoke seam. */
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { electronPage } from "./electron-page-cdp";
import { connectElectronMain } from "./electron-main-cdp";
import { createNativeAppServer, freePort, type StubModelRequest, type NativeAppServerOptions } from "./native-app-server";
import { browserVisionStub } from "./browser-vision-stub";
import { smokeElectronArgs } from "./smoke-browser";

export async function waitBrowser(read: () => Promise<boolean>, label: string) {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    if (await read()) return;
    await new Promise(done => setTimeout(done, 100));
  }
  throw new Error(`Timed out: ${label}`);
}
export async function browserAgentApp(evidence: string, stubToolCall: (request: StubModelRequest) => { name: string; arguments: Record<string, unknown> } | null, rendererDist?: string, gatewayOptions: NativeAppServerOptions = {}) {
  mkdirSync(evidence, { recursive:true });
  const dir = mkdtempSync(join(tmpdir(), "browser-agent-app-"));
  const home = join(dir, "home"); mkdirSync(home); mkdirSync(join(dir, "profile"));
  const visionStub = gatewayOptions.env?.BUTLER_E2E_TIER === "live" ? undefined : await browserVisionStub(join(dir, "vision-stub"), stubToolCall, gatewayOptions.stubReply);
  const gateway = await createNativeAppServer({ ...visionStub?.options, ...gatewayOptions, stubToolCall, uiRoot: rendererDist });
  const inspector = await freePort(), debug = await freePort();
  const executable = process.env.BUTLER_SMOKE_ELECTRON_EXECUTABLE;
  assert.ok(executable, "explicit Electron 44 executable required");
  const logs: string[] = [];
  const electronRoot = resolve(process.env.BUTLER_SMOKE_ELECTRON_APP ?? "packages/butler-app/client/electron");
  const child = spawnElectron(executable, [`--inspect=${inspector}`, `--remote-debugging-port=${debug}`, ...smokeElectronArgs(), electronRoot], {
    onOutput: bytes => logs.push(String(bytes).replace(/(__o\/)[^/\s]+/gu, "$1[redacted]")), env: { ...process.env, HOME: home, BUTLER_HOME: home, BUTLER_DATA: gateway.butlerData,
      BUTLER_APP_ELECTRON_USER_DATA_DIR: join(dir, "profile"), BUTLER_APP_UI_URL: "", BUTLER_APP_RENDERER_DIST: rendererDist ?? process.env.BUTLER_SMOKE_RENDERER_DIST ?? resolve("packages/butler-app/client/ui/dist"),
      BUTLER_APP_SERVER_URL: gateway.url, BUTLER_APP_SERVER_PORT: String(gateway.port), BUTLER_APP_DISABLE_SHELL_REGISTRATION: "1", BUTLER_E2E_TIER: "stub" },
  });
  const module = `process.getBuiltinModule('module').createRequire(${JSON.stringify(join(electronRoot, "package.json"))})`;
  const win = `${module}('electron').BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().startsWith('app://butler/') && !w.webContents.getURL().includes('window=settings'))`;
  let lastExpression = "";
  let inspectorClient: ReturnType<typeof connectElectronMain> | undefined;
  const main = async <T>(expression: string, timeoutMs?: number): Promise<T> => {
    lastExpression = expression;
    inspectorClient ??= connectElectronMain(inspector);
    return (await inspectorClient).evaluate<T>(expression, false, timeoutMs);
  };
  let page: Awaited<ReturnType<typeof electronPage>> | undefined;
  // An attached main inspector holds a quitting App at exit until it disconnects.
  const detachMain = async () => { const client = inspectorClient; inspectorClient = undefined; await (await client?.catch(()=>undefined))?.close(); };
  const stop = async () => {
    page?.close();
    await (await inspectorClient?.catch(()=>undefined))?.close();
    await stopElectronChild(child);
    writeFileSync(join(evidence, "agent.log"), gateway.diagnostics());
    await gateway.stop(); await visionStub?.stop(); writeFileSync(join(evidence, "electron.log"), logs.join("")); rmSync(dir, { recursive: true, force: true });
  };
  try {
    page = await electronPage(debug);
    await main(`${win}.setContentSize(1440,900)`);
    await main(`(() => { ${win}.show();${win}.focus();${win}.webContents.focus(); })()`);
    await main(`${win}.setContentSize(1440,900)`);
    const versions = await main<Record<string, string>>("process.versions");
    assert.equal(versions.electron, "44.5.1");
    writeFileSync(join(evidence, "electron-versions.json"), JSON.stringify(versions, null, 2));
    await main(`(() => { const make=${module}(${JSON.stringify(join(electronRoot, "browser/tabs.mjs"))}).createUserBrowser;
      const dummy=make({getPath:()=>${JSON.stringify(dir)},on:()=>{}},()=>null); const proto=Object.getPrototypeOf(dummy); const publish=proto.publish; const execute=proto.execute;
      const snapshot=proto.snapshot;proto.snapshot=function(){globalThis.browserAgentSubject=this;return snapshot.call(this)};
      proto.publish=function(){globalThis.browserAgentSubject=this;return publish.call(this)};
      // Log tab-open stages. Waiting lines show the App is alive while a stage is pending, so a gap means the App or machine stopped.
      const stage=(name,tab)=>process.stderr.write(JSON.stringify({tab_open:{stage:name,tab:tab?.id,timestamp_ms:Date.now()}})+'\\n');
      proto.execute=async function(frame){
        const opening=frame.op==='tab.open';
        let timer;
        if(opening){
          stage('open_start');
          timer=setInterval(()=>stage('waiting'),1000);
        }
        try{return await execute.call(this,frame)}
        catch(error){globalThis.browserAgentError=String(error.stack);throw error}
        finally{
          if(opening){
            clearInterval(timer);
            stage('open_end');
          }
        }
      };
      const materialize=proto.materialize;
      proto.materialize=function(tab){
        const wired=tab.wired;
        const result=materialize.call(this,tab);
        if(wired || !tab.wired) return result;
        stage('materialized',tab);
        tab.identityReady.then(()=>stage('identity_ready',tab),()=>stage('identity_failed',tab));
        const contents=tab.view.webContents;
        contents.on('did-start-navigation',details=>{
          if(!details.isMainFrame || details.isSameDocument) return;
          if(details.url==='about:blank'){
            stage('blank_started',tab);
            tab.debuggerReady?.then(()=>stage('debugger_ready',tab),()=>stage('debugger_failed',tab));
          }else{
            stage('page_started',tab);
          }
        });
        contents.on('dom-ready',()=>stage('dom_ready',tab));
        return result;
      };
    })()`);
    const call = async <T>(op: string, input: unknown = {}) => page!.expression<T>(`window.butlerBrowser.call(${JSON.stringify(op)},${JSON.stringify(input)})`);
    const shot = async (name: string, preservePointer = false) => {
      // An occluded Electron renderer can pause rAF; focus before awaiting paint.
      await main(`${module}('electron').app.focus({steal:true});${win}.show();${win}.focus();${win}.moveTop();${win}.webContents.focus()`);
      if (!preservePointer) await page!.movePointer(900, 24);
      await waitBrowser(()=>page!.expression("!document.querySelector('[data-slot=tooltip-content]')"), "tooltip closed before screenshot");
      await page!.evaluate(() => new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))));
      await main(`(async()=>{const browser=globalThis.browserAgentSubject;const tab=browser?.tabs.get(browser.activeId);if(tab?.url && tab.view && !tab.covered && !tab.dialog && !tab.view.webContents.isDestroyed() && tab.attached===${win})await tab.view.webContents.executeJavaScript("new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done(true))))")})()`);
      await page!.expression("Promise.all([...document.querySelectorAll('[data-test-class=browser-step-still] img')].map(img=>img.decode()))");
      const facts=await main(`(async()=>{${preservePointer ? "" : `${module}('electron').app.focus({steal:true});${win}.show();${win}.focus();${win}.moveTop();`}const browser=globalThis.browserAgentSubject;const tab=browser?.tabs.get(browser.activeId);let nativePixels;if(tab?.url && tab.view && tab.attached===${win} && !tab.covered && !tab.dialog) {const image=await tab.view.webContents.capturePage(undefined,{stayHidden:true});const pixels=image.getBitmap();let blue=0;for(let n=0;n<pixels.length;n+=4)if(pixels[n]>180 && pixels[n+1]<150 && pixels[n+2]<120)blue++;nativePixels={size:image.getSize(),blue};${smokeCapture ? `process.getBuiltinModule('fs').writeFileSync(${JSON.stringify(join(evidence, `${name}-native.png`))},image.toPNG());` : ""}}await ${win}.webContents.capturePage();return {nativePixels,focused:${win}.isFocused(),native:tab?.url && tab.view && tab.attached===${win} && !tab.covered && !tab.dialog?await tab.view.webContents.executeJavaScript("({text:document.body.innerText,scroll:[scrollX,scrollY],width:innerWidth,height:innerHeight})"):null,attached:tab?.attached===${win},covered:tab?.covered,nativeCovers:browser?.nativeCovers,bounds:tab?.bounds}})()`);
      if (smokeCapture) writeFileSync(join(evidence, `${name}-capture.json`), JSON.stringify(facts));
      const capture = process.env.BUTLER_WINDOW_CAPTURE_EXECUTABLE; assert.ok(capture);
      const source = await main<string>(`${win}.getMediaSourceId()`);
      if (smokeCapture) writeFileSync(join(evidence, `${name}-renderer.png`), await page!.screenshot());
      const directory = smokeCapture ? evidence : mkdtempSync(join(tmpdir(), "butler-window-capture-"));
      const windowPng = join(directory, `${name}.png`);
      try {
        const result = Bun.spawnSync([capture, source.split(":")[1]!, windowPng]);
        assert.equal(result.exitCode, 0, result.stderr.toString());
        const compositor=await main<{ blue:number }>(`(()=>{const t=globalThis.browserAgentSubject?.tabs.get(globalThis.browserAgentSubject.activeId);const png=${module}('electron').nativeImage.createFromPath(${JSON.stringify(windowPng)});const size=png.getSize(),b=png.getBitmap(),bounds=t?.bounds,scale=size.width/${win}.getContentBounds().width;let blue=0;if(bounds)for(let y=Math.ceil(bounds.y*scale);y<(bounds.y+bounds.height)*scale;y++)for(let x=Math.ceil(bounds.x*scale);x<(bounds.x+bounds.width)*scale;x++){const n=(y*size.width+x)*4;if(b[n]>180 && b[n+1]<150 && b[n+2]<120)blue++}return {size,blue,attached:t?.attached===${win},covered:t?.covered,holder:t?.holder,bounds}})()`);
        if (smokeCapture) writeFileSync(join(evidence, `${name}-compositor.json`), JSON.stringify(compositor));
        if ((facts as { nativePixels?:{ blue:number } }).nativePixels?.blue) assert.ok(compositor.blue>0, "native page is present in the complete App window screenshot");
      } finally {
        if (!smokeCapture) rmSync(directory, { recursive: true, force: true });
      }
    };
    // Two-frame sample (timers stand in for frames while the page is hidden). Scroll-driven animations follow the
    // scroll position and never finish; only timed motion counts as moving.
    const sample = (body: string) => page!.expression<string>(`new Promise(done => {
      const moving=node=>{for(let parent=node;parent;parent=parent.parentElement) if(parent.getAnimations().some(a=>a.playState==='running' && a.timeline instanceof DocumentTimeline && a.effect?.getComputedTiming().iterations!==Infinity)) return true;return false;};
      const box=node=>node && !moving(node) ? JSON.stringify(node.getBoundingClientRect()) : null;
      const frame=next=>document.hidden ? setTimeout(next,16) : requestAnimationFrame(next);
      const read=()=>{${body}};
      const first=read();
      frame(()=>frame(()=>done(read()===first ? first : "moving")));
    })`);
    const click = async (name: string) => {
      await main(`${win}.webContents.focus()`);
      const target = `[...document.querySelectorAll('button,[role="button"]')].find(e=>(e.getAttribute('aria-label')||e.textContent)?.trim()===${JSON.stringify(name)})`;
      // A narrow window folds the sidebar while a pane is open; a user shows it with the sidebar toggle.
      // The shell says whether the sidebar is shown (docked or peeking); geometry only says whether the target is reachable.
      let revealed = false;
      await waitBrowser(async () => {
        const state = await sample(`const node=${target};
          if(!node || node.disabled || node.getAttribute('aria-disabled')==='true') return "missing";
          // The icon rail stays beside a docked shell; on a phone it opens with the sidebar.
          const shell=node.closest('[data-test-class="app-sidebar"],[data-left-open]:not([data-panel-layout="docked"]) [data-slot="adaptive-shell-rail"]') && node.closest('[data-left-open]');
          if(shell && shell.getAttribute('data-left-open')!=='true' && shell.getAttribute('data-left-peek')!=='true') return "closed";
          const r=JSON.parse(box(node) ?? "null");
          return r && r.width>0 && r.left>=0 && r.right<=innerWidth ? "ready:"+[r.x,r.y,r.width,r.height].join() : "moving";`);
        if (state === "closed") {
          revealed = true;
          await page!.clickSelector('[data-test-class="chrome-floating-toggle-layer"] button');
        }
        return state.startsWith("ready:");
      }, `button ${name}`);
      await page!.clickText(name, 'button,[role="button"]');
      // Wait for the shell to settle before dismissing any peek that remains open.
      if (revealed) await waitBrowser(async () => !["moving", "busy"].includes(await sample(`return document.getAnimations().some(a=>a.playState==='running' && a.timeline instanceof DocumentTimeline && a.effect?.getComputedTiming().iterations!==Infinity) ? "busy" : JSON.stringify(document.querySelector('[data-test-class="app-sidebar"]')?.getBoundingClientRect());`)), "shell settled");
      if (revealed && await page!.expression(`Boolean(document.querySelector('[data-left-peek="true"]'))`)) {
        const away = await page!.expression<{ x: number; y: number }>(`(() => { const b = document.querySelector('[data-test-class="app-sidebar"]').getBoundingClientRect(); return { x: b.right + 40, y: b.top + b.height / 2 }; })()`);
        await page!.movePointer(away.x, away.y);
        await waitBrowser(() => page!.expression(`!document.querySelector('[data-left-peek="true"]')`), "sidebar peek closed");
      }
    };
    return { gateway, visionRequests: visionStub?.requests, page, main, detachMain, win, call, shot, click, stop, debug, lastMain: () => lastExpression };
  } catch (error) {
    const state = await main(`({windows:${module}('electron').BrowserWindow.getAllWindows().map(w=>({url:w.webContents.getURL(),visible:w.isVisible()})),ready:${module}('electron').app.isReady(),lock:${module}('electron').app.hasSingleInstanceLock(),path:${module}('electron').app.getPath('userData')})`).catch(()=>null);
    writeFileSync(join(evidence, "startup-failure.json"), JSON.stringify({ state, exitCode:child.exitCode, signal:child.signalCode }));
    await stop(); throw error;
  }
}
