import { mkdir, readdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { app, BrowserWindow, nativeImage, session } from "electron";
import { contentOrigin } from "./host-channel.mjs";
import { configureWebSession } from "./identity.mjs";
import { allowed, guardContents, guardPartition, outputWindowOptions } from "./output-check.mjs";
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
let cacheBytes = null;
let pageSession;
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
  if (page) {
    if (origin !== contentOrigin()) return null;
    if (pageSession?.origin !== origin) {
      // Electron retains sessions by name, so an origin change needs a fresh partition name.
      const name = pageSession ? `butler-preview-page-${crypto.randomUUID()}` : "butler-preview-page";
      const partition = session.fromPartition(name, { cache: false });
      guardPartition(partition, origin, () => {});
      pageSession = { origin, partition };
    }
  }
  const partition = page ? pageSession.partition : textPartition();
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
        guardContents(contents, origin, () => { denied = true; });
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

async function storePreview(folder, path, bytes) {
  const temporary = join(folder, `${crypto.randomUUID()}.tmp`);
  await mkdir(folder, { recursive: true });
  try {
    await writeFile(temporary, bytes);
    await rename(temporary, path);
  } finally {
    await rm(temporary, { force: true });
  }
  if (cacheBytes !== null) {
    cacheBytes += bytes.length;
    if (cacheBytes <= CACHE_LIMIT) return;
  }
  const entries = await readdir(folder, { withFileTypes: true });
  const files = await Promise.all(entries.filter(entry => entry.isFile() && /^[a-f0-9]{64}\.(jpg|png)$/.test(entry.name))
    .map(async entry => { const path = join(folder, entry.name); return { path, info: await stat(path) }; }));
  cacheBytes = files.reduce((sum, { info }) => sum + info.size, 0);
  if (cacheBytes <= CACHE_LIMIT) return;
  for (const { path, info } of files.sort((a, b) => a.info.mtimeMs - b.info.mtimeMs)) {
    if (cacheBytes <= CACHE_LIMIT) break;
    await rm(path, { force: true });
    cacheBytes -= info.size;
  }
}

async function preview(key, source, origin) {
  const folder = join(app.getPath("userData"), "library-previews");
  for (const [ext, mime] of [["jpg", "jpeg"], ["png", "png"]]) {
    const cached = await readFile(join(folder, `${key}.${ext}`)).catch(() => null);
    if (cached?.length) return { src: `data:image/${mime};base64,${cached.toString("base64")}` };
  }
  if (active < 2) active++;
  else await new Promise(resolve => waiting.push(resolve));
  try {
    const image = await (source.kind === "file" ? fileThumbnail(source) : capture(source, origin));
    if (!image || image.isEmpty()) return { src: null };
    const thumbnail = image.getSize().width > 480 ? image.resize({ width: 480 }) : image;
    const bitmap = thumbnail.toBitmap();
    let alpha = 3;
    while (alpha < bitmap.length && bitmap[alpha] === 255) alpha += 4;
    const transparent = alpha < bitmap.length;
    const bytes = transparent ? thumbnail.toPNG() : thumbnail.toJPEG(80);
    if (!bytes.length) return { src: null };
    const path = join(folder, `${key}.${transparent ? "png" : "jpg"}`);
    cacheWrites = cacheWrites.then(() => storePreview(folder, path, bytes)).catch(() => {});
    await cacheWrites;
    return { src: `data:image/${transparent ? "png" : "jpeg"};base64,${bytes.toString("base64")}` };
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
  const valid = source?.kind === "page" ? origin != null && origin === contentOrigin() && allowed(source.url, origin)
    : source?.kind === "text" ? typeof source.html === "string" && source.html.length <= 200_000
    : source?.kind === "file" && url?.origin === URL.parse(serverUrl)?.origin && typeof source.name === "string";
  if (typeof key !== "string" || !KEY.test(key) || !valid) throw new Error("invalid_preview");
  if (!inFlight.has(key)) inFlight.set(key, preview(key, source, origin).finally(() => inFlight.delete(key)));
  return inFlight.get(key);
}
