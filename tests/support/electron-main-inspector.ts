/** Launch with --inspect-brk. This returns once the main script is about to run and Node bootstrap is complete, so evaluation cannot interrupt bootstrap. */
import { closeSync, openSync, writeSync } from "node:fs";

export async function mainInspector(port: number, running: () => boolean = () => true) {
  const deadline = Date.now() + 60_000;
  let targets: Array<{ webSocketDebuggerUrl: string }> = [];
  while (!targets.length && Date.now() < deadline) {
    if (!running()) throw new Error("Electron exited before inspector opened");
    targets = await fetch(`http://127.0.0.1:${port}/json/list`).then(r => r.json()).catch(() => []);
    if (!targets.length) await Bun.sleep(100);
  }
  if (!targets[0]) throw new Error("Main inspector unavailable");
  const socket = new WebSocket(targets[0].webSocketDebuggerUrl);
  await new Promise<void>((done, fail) => {
    socket.addEventListener("open", () => done(), { once: true });
    socket.addEventListener("error", () => fail(new Error("Inspector connection failed")), { once: true });
  });
  let id = 0, snapshotFile: number | undefined;
  const pending = new Map<number, { done: (value: any) => void; fail: (error: Error) => void }>();
  const { promise: started, resolve: mainStarted, reject: mainExited } = Promise.withResolvers<void>();
  socket.addEventListener("message", event => {
    const reply = JSON.parse(String(event.data));
    if (reply.method === "HeapProfiler.addHeapSnapshotChunk" && snapshotFile !== undefined) writeSync(snapshotFile, reply.params.chunk);
    if (reply.method === "Debugger.paused") mainStarted();
    const entry = pending.get(reply.id); if (!entry) return;
    pending.delete(reply.id);
    if (reply.error || reply.result?.exceptionDetails) entry.fail(new Error(JSON.stringify(reply)));
    else entry.done(reply.result);
  });
  const send = (method: string, params = {}) => new Promise<any>((done, fail) => {
    const request = ++id;
    const timer = setTimeout(() => { pending.delete(request); fail(new Error(`Inspector request timed out: ${method}`)); }, 30_000);
    pending.set(request, { done: value => { clearTimeout(timer); done(value); }, fail: error => { clearTimeout(timer); fail(error); } });
    socket.send(JSON.stringify({ id: request, method, params }));
  });
  socket.addEventListener("close", () => mainExited(new Error("Electron exited before its main script started")), { once: true });
  void started.catch(() => {});
  await send("Debugger.enable");
  await send("Runtime.runIfWaitingForDebugger");
  await started;
  await send("Debugger.resume");
  await send("Debugger.disable");
  return {
    async evaluate<T>(expression: string): Promise<T> {
      const result = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      return result.result.value as T;
    },
    async evaluateInstances<T>(prototype: string, functionDeclaration: string): Promise<T> {
      const objectGroup = `smoke-instances-${id}`;
      try {
        const result = await send("Runtime.evaluate", { expression: prototype, objectGroup });
        const objects = await send("Runtime.queryObjects", { prototypeObjectId: result.result.objectId, objectGroup });
        const value = await send("Runtime.callFunctionOn", { objectId: objects.objects.objectId, functionDeclaration, awaitPromise: true, returnByValue: true, objectGroup });
        return value.result.value as T;
      } finally { await send("Runtime.releaseObjectGroup", { objectGroup }); }
    },
    async snapshot(path: string) {
      if (snapshotFile !== undefined) throw new Error("Snapshot already active");
      snapshotFile = openSync(path, "w", 0o600);
      try { await send("HeapProfiler.takeHeapSnapshot", { reportProgress: false }); }
      finally { closeSync(snapshotFile); snapshotFile = undefined; }
    },
    close() { for (const entry of pending.values()) entry.fail(new Error("Inspector closed")); pending.clear(); socket.close(); },
  };
}
