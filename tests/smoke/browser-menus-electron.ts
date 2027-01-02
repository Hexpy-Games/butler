import { strict as assert } from "node:assert";
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { browserAgentApp, waitBrowser } from "../support/browser-agent-app";
import { shellReady } from "../support/browser-shell-acceptance";
import { getAppCopy } from "../../packages/butler-i18n/src/index.ts";
import { APP_CACHE_BUDGET } from "../../packages/butler-app/client/ui/src/app/cacheBudget";

const evidence = process.env.BUTLER_BROWSER_EVIDENCE;
assert.ok(evidence);
const downloads = join(evidence, "downloads");
mkdirSync(downloads, { recursive: true });
const image = "packages/butler-app/client/ui/src/assets/butler-mark.png";
const clip = "packages/butler-app/client/ui/src/libs/design-system/blocks/ArtifactPreview/samples/sample.webm";
const fixture = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch(request) {
  const path = new URL(request.url).pathname;
  if (path === "/image.png") return new Response(Bun.file(image), { headers: { "content-type": "image/png" } });
  if (path === "/clip.webm") return new Response(Bun.file(clip), { headers: { "content-type": "video/webm" } });
  if (path === "/next") return new Response("<!doctype html><title>Next page</title><h1>Next page</h1>", { headers: { "content-type": "text/html" } });
  return new Response(`<!doctype html><meta charset="utf-8"><title>Menu page</title>
    <style>body{margin:24px;font:18px system-ui} img{width:64px;height:64px;background:#ddd} video{display:block;width:240px;height:135px}</style>
    <h1>Menu page</h1><div id="page" style="height:48px"></div><a id="link" href="/next">Next page</a>
    <p><img id="image" src="/image.png" alt="Image"> <a href="/next"><img id="linked-image" src="/image.png" alt="Linked image"></a></p>
    <p id="selection">https://example.test/selected</p><p><input id="editable" value="Editable text"></p>
    <video id="video" src="/clip.webm" controls muted></video>`, { headers: { "content-type": "text/html" } });
} });
const url = `http://www.fixture-menu.test:${fixture.port}/`;
const local = fixture.url.href;
process.env.BUTLER_SMOKE_ELECTRON_ARGS = JSON.stringify([
  ...JSON.parse(process.env.BUTLER_SMOKE_ELECTRON_ARGS ?? "[]"),
  "--host-resolver-rules=MAP www.fixture-menu.test 127.0.0.1, MAP www.google.com ~NOTFOUND",
]);
const app = await browserAgentApp(evidence, () => null).catch(error => { fixture.stop(true); throw error; });
const electron = `process.getBuiltinModule('module').createRequire(${JSON.stringify(join(process.cwd(), "packages/butler-app/client/electron/package.json"))})('electron')`;
const browser = "globalThis.browserAgentSubject";
const contents = (id: string) => `${browser}.tabs.get(${JSON.stringify(id)}).view.webContents`;
const state = () => app.call<{ activeId: string; pageMenu: unknown; tabs: { id: string; owner: string; url: string; muted: boolean; inUse: boolean }[] }>("state");
const menu = '[data-slot="dropdown-menu-content"][data-state="open"]';
const labels = () => app.page.expression<string[]>(`Array.from(document.querySelectorAll('${menu} [role=menuitem]'),node=>Array.from(node.childNodes).filter(child=>child.nodeType===3).map(child=>child.textContent).join("").trim())`);
const dismiss = async () => {
  await app.page.press("Escape");
  await waitBrowser(() => app.page.expression(`!document.querySelector('${menu}')`), "menu dismissed");
};
const select = async (label: string) => {
  const items = await labels();
  const index = items.indexOf(label);
  assert.ok(index >= 0, label);
  const child = await app.page.expression<number>(`(()=>{
    const menu=document.querySelector('${menu}'), item=menu.querySelectorAll('[role=menuitem]')[${index}];
    return [...menu.children].indexOf(item)+1;
  })()`);
  await app.page.clickSelector(`${menu} > :nth-child(${child})`);
  await waitBrowser(() => app.page.expression(`!document.querySelector('${menu}')`), "menu action dismissed");
};
async function rightTab(index: number) {
  const { x, y } = await app.page.expression<{ x: number; y: number }>(`(()=>{const n=[...document.querySelectorAll('[role=tab]')].filter(e=>!e.closest('[inert]'))[${index}],r=n.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()`);
  await app.page.rightClick(x, y);
  await waitBrowser(async () => (await labels()).length > 0, "tab menu displayed");
}
async function rightPage(id: string, selector: string, opens = true) {
  const tab = `${browser}.tabs.get(${JSON.stringify(id)})`;
  await waitBrowser(() => app.main(`Boolean(${tab}?.attached===${app.win} && ${tab}.view?.getVisible() && !${contents(id)}.isLoading())`), "page attached");
  await app.main(`(async()=>{const t=${tab},c=t.view.webContents;
    const r=await c.executeJavaScript(${JSON.stringify(`document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect().toJSON()`)});
    const scale=t.bounds?.scale??c.getZoomFactor(), x=Math.round((r.x+Math.min(36,r.width/2))*scale), y=Math.round((r.y+Math.min(32,r.height/2))*scale);
    for(const type of ['mouseDown','mouseUp']) c.sendInputEvent({type,x,y,button:'right',clickCount:1});
  })()`);
  if (opens) await waitBrowser(async () => Boolean((await state()).pageMenu) && (await labels()).length > 0, "page menu displayed");
}
/** On a zoomed page, a link in the page's far corner opens its menu at the pointer and inside the window. */
async function menuNearClick(id: string, selector: string) {
  const link = `document.querySelector(${JSON.stringify(selector)})`;
  await app.main(`${contents(id)}.setZoomFactor(1.25);${contents(id)}.executeJavaScript(${JSON.stringify(`Object.assign(${link}.style,{position:"fixed",right:"16px",bottom:"16px"});new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done(true))))`)})`);
  const click = await app.main<{ x: number; y: number }>(`(async()=>{const t=${browser}.tabs.get(${JSON.stringify(id)}),c=t.view.webContents,b=t.view.getBounds(),z=c.getZoomFactor();
    const r=await c.executeJavaScript(${JSON.stringify(`${link}.getBoundingClientRect().toJSON()`)});
    const x=Math.round((r.x+r.width/2)*z), y=Math.round((r.y+r.height/2)*z);
    for(const type of ['mouseDown','mouseUp']) c.sendInputEvent({type,x,y,button:'right',clickCount:1});
    return {x:b.x+x,y:b.y+y};
  })()`);
  await waitBrowser(async () => (await labels()).length > 0, "zoomed page menu displayed");
  const { rect, width, height } = await app.page.expression<{ rect: { left: number; top: number; right: number; bottom: number }; width: number; height: number }>(
    `({rect:document.querySelector('${menu}').getBoundingClientRect().toJSON(),width:innerWidth,height:innerHeight})`);
  const distance = Math.hypot(Math.max(rect.left - click.x, click.x - rect.right, 0), Math.max(rect.top - click.y, click.y - rect.bottom, 0));
  assert.ok(distance <= 24, `menu is ${distance}px from the click: ${JSON.stringify({ click, rect })}`);
  assert.ok(rect.left >= 0 && rect.top >= 0 && rect.right <= width && rect.bottom <= height, JSON.stringify({ rect, width, height }));
  await dismiss();
  await app.main(`${contents(id)}.setZoomFactor(1);${contents(id)}.executeJavaScript(${JSON.stringify(`${link}.removeAttribute("style")`)})`);
}

try {
  await app.main(`${electron}.app.setPath("downloads", ${JSON.stringify(downloads)})`);
  await app.gateway.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "en", appearance_theme: "light" }) });
  await app.page.reload();
  await shellReady(app, "en");
  await app.click(getAppCopy("en-US").lists.butler);
  await app.click("Browser");
  await app.call("open");
  const first = await app.call<string>("create", { url });
  await rightTab(0);
  assert.deepEqual(await labels(), ["Reload", "Duplicate tab", "New tab to the right", "Mute tab", "Add bookmark", "Copy address",
    "Move to a conversation", "Close tab", "Close other tabs", "Close tabs to the right", "Reopen closed tab"]);
  await app.shot("tab", true);
  await select("Duplicate tab");
  const duplicate = (await state()).activeId;
  assert.deepEqual((await state()).tabs.map(tab => [tab.id, tab.url]), [[first, url], [duplicate, url]]);
  await rightTab(1);
  await select("Mute tab");
  assert.equal(await app.main(`${contents(duplicate)}.isAudioMuted()`), true);
  await rightTab(0);
  await select("Close tabs to the right");
  await waitBrowser(async () => (await state()).tabs.length === 1 && (await state()).activeId === first, "right tab closed");
  await rightTab(0);
  await select("Reopen closed tab");
  assert.deepEqual((await state()).tabs.map(tab => [tab.owner, tab.url]), [["mine", url], ["mine", url]]);

  const empty = await app.call<string>("create");
  await rightTab(2);
  await app.shot("tab-empty", true);
  await dismiss();
  for (let attempt = 0; attempt < 4; attempt++) {
    await rightTab(0);
    await Bun.sleep(300);
    assert.ok((await labels()).length > 0);
    await dismiss();
  }
  await app.call("close", { id: empty });
  const chat = await app.call<string>("create", { owner: "conversation:general", url: local });
  await rightTab(2);
  await app.shot("tab-conversation", true);
  await app.page.clickSelector('[data-slot="address-field"] [role="button"]');
  await waitBrowser(() => app.page.expression(`!document.querySelector('${menu}')`), "address click dismissed the tab menu");
  assert.equal(await app.page.expression("document.activeElement === document.querySelector('[data-slot=address-field] input')"), true);

  await app.call("activate", { id: first });
  await rightPage(first, "#page");
  assert.deepEqual((await labels()).slice(0, 5), ["Back", "Forward", "Reload", "Add view to chat", "Print…"]);
  assert.ok(!(await labels()).includes("Inspect"));
  await app.shot("page", true);
  await app.page.clickSelector('[data-slot="address-field"] [role="button"]');
  await waitBrowser(async () => !(await state()).pageMenu && await app.page.expression(`!document.querySelector('${menu}')`), "address click dismissed the page menu");
  assert.equal(await app.page.expression("document.activeElement === document.querySelector('[data-slot=address-field] input')"), true);
  assert.equal(await app.main(`${app.win}.webContents.isFocused() && !${contents(first)}.isFocused()`), true);
  await rightPage(first, "#page");
  const pagePoint = await app.page.expression<{ x: number; y: number }>(`(() => {
    const { left, top } = document.querySelector("#browser-page").getBoundingClientRect();
    return { x: left + 8, y: top + 8 };
  })()`);
  await app.page.pointerDown(pagePoint.x, pagePoint.y);
  await app.page.pointerUp(pagePoint.x, pagePoint.y);
  await waitBrowser(() => app.main(`${contents(first)}.isFocused()`), "page click restored focus");
  await app.call("activate", { id: chat });
  await app.page.clickSelector('[data-slot="titlebar-leading"] button');
  await rightPage(chat, "#page");
  assert.equal((await labels()).at(-1), "Inspect");
  await app.shot("page-local", true);
  await select("Add view to chat");
  await waitBrowser(() => app.page.expression("Boolean(document.querySelector('[data-slot=element-chip]'))"), "attachment chip in composer");
  const draft = await app.page.expression<{ element_attachments: { metadata: { untrusted_content: { kind: string } } }[] }>(
    'window.butlerApp.readCachedComposerDraft({sessionId:"general"})');
  assert.equal(draft.element_attachments[0]?.metadata.untrusted_content.kind, "untrusted_web_page_data");

  await rightPage(chat, "#link");
  assert.ok(!(await labels()).includes("Copy"));
  await app.shot("link", true);
  await select("Open in new tab");
  const linked = await state();
  assert.equal(linked.tabs.find(tab => tab.id === linked.activeId)?.url, new URL("/next", local).href);
  await app.call("activate", { id: chat });

  await app.main(`(()=>{globalThis.externalLinks=[];${electron}.shell.openExternal=async url=>{globalThis.externalLinks.push(url)}})()`);
  await rightPage(chat, "#link");
  const outside = (await labels()).find(label => label.startsWith("Open in ") && label !== "Open in new tab");
  assert.ok(outside);
  await select(outside);
  await waitBrowser(() => app.main("globalThis.externalLinks.length>0"), "link opened outside");
  assert.deepEqual(await app.main("globalThis.externalLinks"), [new URL("/next", local).href]);
  await menuNearClick(chat, "#link");

  await rightPage(chat, "#image");
  await app.shot("image", true);
  await select("Save image");
  await waitBrowser(async () => existsSync(join(downloads, "image.png")) &&
    (await app.call<{ name: string; state: string }[]>("downloads")).some(item => item.name === "image.png" && item.state === "done"), "image saved");
  await rightPage(chat, "#linked-image");
  await app.shot("linked-image", true);
  await dismiss();

  const selectText = "(()=>{const range=document.createRange();range.selectNodeContents(document.querySelector('#selection'));const s=getSelection();s.removeAllRanges();s.addRange(range);return true})()";
  await app.main(`${contents(chat)}.executeJavaScript(${JSON.stringify(selectText)})`);
  await rightPage(chat, "#selection");
  const search = (await labels()).find(label => label.startsWith("Search Google for"));
  assert.ok(search);
  await app.shot("selection", true);
  await select(search);
  const searched = await state();
  assert.equal(new URL(searched.tabs.find(tab => tab.id === searched.activeId)!.url).searchParams.get("q"), "https://example.test/selected");
  await app.call("activate", { id: chat });

  await app.main(`${contents(chat)}.executeJavaScript(${JSON.stringify(selectText)})`);
  await rightPage(chat, "#selection");
  await select("Quote in chat");
  const composerQuotes = `Array.from(document.querySelectorAll('[data-test-class="composer-card"] [data-slot="quoted-passage"]'), node => node.textContent)`;
  await waitBrowser(async () => (await app.page.expression<string[]>(composerQuotes)).includes("https://example.test/selected"), "page passage in composer");
  await waitBrowser(async () => await app.page.expression<boolean>(`Boolean(document.querySelector('[data-test-class="composer-card"]')?.contains(document.activeElement))`) && await app.main<boolean>(`${app.win}.webContents.isFocused()`), "composer takes focus");
  const cachedDraft = 'window.butlerApp.readCachedComposerDraft({sessionId:"general"})';
  const quotedDraft = await app.page.expression<{ quotes: unknown[] }>(cachedDraft);
  assert.deepEqual(quotedDraft.quotes, [{
    source: { kind: "page", url: local, title: "Menu page" }, text: "https://example.test/selected",
  }]);

  await app.main(`${contents(chat)}.executeJavaScript(${JSON.stringify(
    `document.querySelector('#selection').textContent = 'x'.repeat(${APP_CACHE_BUDGET.maxComposerDraftBytes});${selectText}`
  )})`);
  await rightPage(chat, "#selection");
  await select("Quote in chat");
  await waitBrowser(() => app.page.expression(`Array.from(document.querySelectorAll('[data-sonner-toast][data-type="error"]')).some(node => node.textContent.includes("The selected text is too long."))`), "long selection rejected");
  assert.deepEqual(await app.page.expression(cachedDraft), quotedDraft);
  assert.deepEqual(await app.page.expression(composerQuotes), ["https://example.test/selected"]);

  await rightPage(chat, "#editable");
  await app.shot("editable", true);
  await dismiss();
  await rightPage(chat, "#video");
  assert.ok((await labels()).includes("Save video"));
  await app.shot("video", true);
  await app.main(`${contents(chat)}.loadURL(${JSON.stringify(new URL("/next", local).href)})`);
  await waitBrowser(async () => !(await state()).pageMenu && await app.page.expression(`!document.querySelector('${menu}')`), "navigation closed the menu");
  await app.call("control", { id: chat, holder: "agent" });
  await app.main(`${browser}.execute({op:"use.started",id:"menus-use",session:"general",tab:${JSON.stringify(chat)}})`);
  assert.equal((await state()).tabs.find(tab => tab.id === chat)?.inUse, true);
  await rightPage(chat, "h1", false);
  await app.page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
  assert.equal((await state()).pageMenu, null);
  assert.deepEqual(await labels(), []);
  await app.main(`${browser}.execute({op:"use.ended",args:{id:"menus-use"}})`);
} finally {
  try { await app.stop(); }
  finally { fixture.stop(true); }
}
