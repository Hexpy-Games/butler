import { mkdir, readdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { app, BrowserWindow, nativeImage, session } from "electron";
import { configureWebSession } from "./identity.mjs";
import { allowed, guard, outputWindowOptions } from "./output-check.mjs";
import { loadOutsideNavigation } from "./settled-load.mjs";

const KEY = /^[a-f0-9]{64}$/;
const CACHE_LIMIT = 32 * 1024 * 1024;
const FILE_LIMIT = 100 * 1024 * 1024;
const TEXT_PAGE = `<!doctype html><meta charset=utf-8><style>
  body { background: white; color: #1f2328; font: 15px/1.55 -apple-system, "Segoe UI", system-ui, sans-serif;
    margin: 0; padding: 48px 56px; }
  h1 { font-size: 1.6em; } h2 { font-size: 1.3em; } h3 { font-size: 1.15em; }
  pre { white-space: pre-wrap; overflow-wrap: anywhere; } img { display: none; }
</style><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">`;
const inFlight = new Map();
const waiting = [];
let active = 0;
let cacheWrites = Promise.resolve();
let textSession;

/** One session for every text page: no network but data: URLs, no downloads. */
function textPartition() {
  if (textSession) return textSession;
  textSession = session.fromPartition("butler-preview-text", { cache: false });
  textSession.on("will-download", event => event.preventDefault());
  textSession.webRequest.onBeforeRequest((details, callback) => callback({ cancel: !details.url.startsWith("data:") }));
  return textSession;
}

async function capture(source, origin) {
  const page = source.kind === "page";
  const partition = page ? session.fromPartition(`butler-preview-${crypto.randomUUID()}`, { cache: false }) : textPartition();
  const host = new BrowserWindow({
    ...outputWindowOptions, width: page ? 1280 : 800, height: page ? 960 : 1000,
    webPreferences: { ...outputWindowOptions.webPreferences, session: partition, javascript: page },
  });
  const contents = host.webContents;
  let denied = false;
  let timeout;
  try {
    const render = async () => {
      if (page) {
        guard(contents, partition, origin, () => { denied = true; });
        await new Promise(resolve => setTimeout(resolve, 0));
        await configureWebSession(partition);
        if (host.isDestroyed()) return null;
        await loadOutsideNavigation(contents, source.url);
      } else {
        contents.setWindowOpenHandler(() => ({ action: "deny" }));
        for (const event of ["will-navigate", "will-frame-navigate", "will-redirect"]) {
          contents.on(event, event => event.preventDefault());
        }
        await loadOutsideNavigation(contents, "data:text/html;charset=utf-8," + encodeURIComponent((TEXT_PAGE + source.html).toWellFormed()));
      }
      const image = await contents.capturePage(undefined, { stayHidden: true });
      return page && (denied || !allowed(contents.getURL(), origin)) ? null : image;
    };
    // A render that loses the race may still reject once its window is gone.
    return await Promise.race([render().catch(() => null), new Promise(resolve => { timeout = setTimeout(resolve, 7500, null); })]);
  } finally {
    clearTimeout(timeout);
    if (!host.isDestroyed()) host.destroy();
  }
}

async function fileThumbnail({ url, name }) {
  const response = await fetch(url, { signal: AbortSignal.timeout(10_000), redirect: "error" });
  try {
    if (!response.ok || !response.body || Number(response.headers.get("content-length")) > FILE_LIMIT) return null;
    const chunks = [];
    let size = 0;
    for await (const chunk of response.body) {
      size += chunk.length;
      if (size > FILE_LIMIT) return null;
      chunks.push(chunk);
    }
    const bytes = Buffer.concat(chunks, size);
    const ext = extname(name);
    const file = join(tmpdir(), `butler-preview-${crypto.randomUUID()}${/^\.[a-z0-9]{1,8}$/i.test(ext) ? ext : ""}`);
    try {
      await writeFile(file, bytes, { mode: 0o600 });
      const image = await nativeImage.createThumbnailFromPath(file, { width: 480, height: 480 }).catch(() => null);
      if (image && !image.isEmpty()) return image;
    } catch {
      // Decode directly when the temporary copy or OS thumbnailer is unavailable.
    } finally {
      await rm(file, { force: true }).catch(() => {});
    }
    return nativeImage.createFromBuffer(bytes);
  } finally {
    if (response.body && !response.body.locked) await response.body.cancel().catch(() => {});
  }
}

async function storePreview(folder, path, jpeg) {
  const temporary = join(folder, `${crypto.randomUUID()}.tmp`);
  await mkdir(folder, { recursive: true });
  try {
    await writeFile(temporary, jpeg);
    await rename(temporary, path);
  } finally {
    await rm(temporary, { force: true });
  }
  const entries = await readdir(folder, { withFileTypes: true });
  const files = await Promise.all(entries.filter(entry => entry.isFile() && /^[a-f0-9]{64}\.jpg$/.test(entry.name))
    .map(async entry => { const path = join(folder, entry.name); return { path, info: await stat(path) }; }));
  let total = files.reduce((sum, { info }) => sum + info.size, 0);
  for (const { path, info } of files.sort((a, b) => a.info.mtimeMs - b.info.mtimeMs)) {
    if (total <= CACHE_LIMIT) break;
    await rm(path, { force: true });
    total -= info.size;
  }
}

async function preview(key, source, origin) {
  const folder = join(app.getPath("userData"), "library-previews");
  const path = join(folder, `${key}.jpg`);
  const cached = await readFile(path).catch(() => null);
  if (cached?.length) return { src: `data:image/jpeg;base64,${cached.toString("base64")}` };
  if (active < 2) active++;
  else await new Promise(resolve => waiting.push(resolve));
  try {
    const image = await (source.kind === "file" ? fileThumbnail(source) : capture(source, origin));
    if (!image || image.isEmpty()) return { src: null };
    const jpeg = (image.getSize().width > 480 ? image.resize({ width: 480 }) : image).toJPEG(80);
    if (!jpeg.length) return { src: null };
    cacheWrites = cacheWrites.then(() => storePreview(folder, path, jpeg)).catch(() => {});
    await cacheWrites;
    return { src: `data:image/jpeg;base64,${jpeg.toString("base64")}` };
  } catch {
    return { src: null };
  } finally {
    const next = waiting.shift();
    if (next) next();
    else active--;
  }
}

export function libraryPreview(input, serverUrl) {
  const { key, source } = input ?? {};
  const url = typeof source?.url === "string" ? URL.parse(source.url) : null;
  const origin = url?.origin;
  const valid = source?.kind === "page" ? origin?.startsWith("http://127.0.0.1:") && allowed(source.url, origin)
    : source?.kind === "text" ? typeof source.html === "string" && source.html.length <= 200_000
    : source?.kind === "file" && url?.origin === URL.parse(serverUrl)?.origin && typeof source.name === "string";
  if (typeof key !== "string" || !KEY.test(key) || !valid) throw new Error("invalid_preview");
  if (!inFlight.has(key)) inFlight.set(key, preview(key, source, origin).finally(() => inFlight.delete(key)));
  return inFlight.get(key);
}
