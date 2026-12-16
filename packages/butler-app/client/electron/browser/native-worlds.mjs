import {ipcMain} from 'electron';
import {randomUUID} from 'node:crypto';
export const NATIVE_WORLD = "butler-browser-native";
export const NATIVE_BINDING = "__butlerNativeWorld";

const tabs=new Map(),pending=new Map();
ipcMain.on('butler-browser-world:ready',(event,name)=>{
  const tab=tabs.get(event.sender.id);
  if(tab && /^butler-browser-[0-9a-f-]+$/u.test(name)) {
    for (const [key, frame] of tab.nativeFrames) {
      if (frame.isDestroyed() || frame.detached || key !== name && frame === event.senderFrame) {
        tab.nativeFrames.delete(key);
        tab.nativeContexts.delete(key);
      }
    }
    tab.nativeFrames.set(name,event.senderFrame);
    if (tab.holder === "user") syncUserHeld(tab, [event.senderFrame]);
  }
});
ipcMain.on('butler-browser-world:result',(event,id,ok,value)=>{
  const request=pending.get(id);
  if(!request || request.frame!==event.senderFrame || request.contentsId!==event.sender.id)return;
  clearTimeout(request.timer);pending.delete(id);
  if(ok)request.resolve(value);else request.reject(new Error('frame_unavailable'));
});
export function attachNativeWorlds(tab) {
  const contents=tab.view.webContents;
  tab.nativeFrames=new Map();tab.nativeContexts=new Map();tab.nativeWaits=new Map();tabs.set(contents.id,tab);
  contents.once('destroyed',()=>{
    tabs.delete(contents.id);
    for(const [id,request] of pending) if(request.contentsId===contents.id){clearTimeout(request.timer);pending.delete(id);request.reject(new Error('frame_unavailable'));}
  });
}
export function syncUserHeld(tab, frames = tab.nativeFrames?.values() ?? []) {
  const code = `globalThis.__butlerUserHeld=${tab.holder === "user"}`;
  for (const frame of frames) void worldOf(tab, frame)?.executeJavaScriptInIsolatedWorld(9001, [{ code }]).catch(() => {});
}
/** The preload world of a WebFrameMain once its preload reported ready; needs no debugger. */
/** `wait` is for a call that resolves on a page event (a pick watch): no deadline, the caller can stop waiting. */
export function nativeWorldOf(tab,target,wait=false) {
  if(!target || target.isDestroyed()) return undefined;
  return worldOf(tab,[...tab.nativeFrames.values()].find(frame=>frame===target || !frame.isDestroyed() && frame.processId===target.processId && frame.routingId===target.routingId),wait);
}
export function worldOf(tab,frame,wait=false) {
  if(!frame || frame.isDestroyed() || frame.detached)return undefined;
  return {executeJavaScriptInIsolatedWorld:(world,scripts)=>new Promise((resolve,reject)=>{
    const id=randomUUID(),timer=wait?null:setTimeout(()=>{pending.delete(id);reject(new Error('frame_unavailable'))},5000);
    pending.set(id,{frame,contentsId:tab.view.webContents.id,timer,resolve,reject});
    try{frame.send('butler-browser-world:call',id,scripts[0].code,world)}catch(error){clearTimeout(timer);pending.delete(id);reject(error)}
  })};
}

export function nativeBindingCalled(tab, sessionId, value) {
  if (value.name !== NATIVE_BINDING) return;
  const resolve = tab.nativeWaits.get(value.payload);
  if (!resolve) return;
  resolve({ sessionId: sessionId || undefined, contextId: value.executionContextId });
  tab.nativeWaits.delete(value.payload);
}

export async function resolveNativeContexts(tab) {
  if ([...tab.nativeFrames.keys()].every(token => tab.nativeContexts.has(token))) return;
  const api = tab.view.webContents.debugger;
  const bindingParams = { name: NATIVE_BINDING, executionContextName: NATIVE_WORLD };
  await Promise.all([
    api.sendCommand("Runtime.addBinding", bindingParams).catch(() => {}),
    ...[...new Set(tab.frameSessions.values())].map(sessionId =>
      api.sendCommand("Runtime.addBinding", bindingParams, sessionId).catch(() => {})),
  ]);
  await Promise.all([...tab.nativeFrames].map(async ([token, frame]) => {
    if (tab.nativeContexts.has(token)) return;
    const world = worldOf(tab, frame);
    if (!world) return;
    const { promise: binding, resolve } = Promise.withResolvers();
    let timer;
    const deadline = new Promise(done => { timer = setTimeout(done, 2000); });
    tab.nativeWaits.set(token, resolve);
    const code = `typeof globalThis.__butlerNativeWorld === "function" && (globalThis.__butlerNativeWorld(${JSON.stringify(token)}), true)`;
    let context;
    try {
      context = await Promise.race([deadline, world.executeJavaScriptInIsolatedWorld(9001, [{ code }])
        .then(value => value === true ? binding : undefined, () => undefined)]);
    } finally {
      clearTimeout(timer);
      if (tab.nativeWaits.get(token) === resolve) tab.nativeWaits.delete(token);
    }
    if (!context) return;
    const { sessionId, contextId } = context;
    try {
      const { result: { objectId } } = await api.sendCommand("Runtime.evaluate", { contextId, expression: "document" }, sessionId);
      let node;
      try {
        ({ node } = await api.sendCommand("DOM.describeNode", { objectId }, sessionId));
      } finally {
        await api.sendCommand("Runtime.releaseObject", { objectId }, sessionId);
      }
      if (tab.nativeFrames.get(token) === frame) tab.nativeContexts.set(token, { sessionId, contextId, documentNode: node.backendNodeId });
    } catch {}
  }));
}

export function nativeContextOf(tab, sessionId, documentNode) {
  for (const entry of tab.nativeContexts) {
    const [, context] = entry;
    if (context.sessionId === sessionId && context.documentNode === documentNode) return entry;
  }
}
