import { mkdir, readdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { app, BrowserWindow, nativeImage, session } from "electron";
import { contentOrigin, uploadLibraryPreview } from "./host-channel.mjs";
import { configureWebSession } from "./identity.mjs";
import { allowed, guardContents, guardPartition, outputWindowOptions } from "./output-check.mjs";
import { loadOutsideNavigation } from "./settled-load.mjs";

const KEY = /^[a-f0-9]{64}$/;
const CACHE_LIMIT = 32 * 1024 * 1024;
const FILE_LIMIT = 100 * 1024 * 1024;
// LibraryCard uses MediaFrame's default 16:10 aspect.
const CARD_ASPECT = 16 / 10;
const TEXT_PAGE = `<!doctype html><meta charset=utf-8><style>
  /* Font stack copied from --font-body in libs/design-system/tokens.css. */
  body { background: white; color: #1f2328; font: 17px/1.45
    "Pretendard Variable", Pretendard, -apple-system, BlinkMacSystemFont,
    system-ui, "Apple SD Gothic Neo", "Malgun Gothic", "Noto Sans KR",
    "Noto Sans CJK KR", "Segoe UI", Roboto, sans-serif, "Apple Color Emoji",
    "Segoe UI Emoji", "Noto Color Emoji";
    margin: 0; padding: 56px 20px 12px; }
  h1 { font-size: 1.45em; } h2 { font-size: 1.25em; } h3 { font-size: 1.1em; }
  h1, h2, h3, p, ul, ol, pre, table { margin: 0 0 .45em; }
  table { border-collapse: collapse; }
  td, th { border: 1px solid #d0d7de; padding: 2px 6px; }
  pre { white-space: pre-wrap; overflow-wrap: anywhere; font: inherit; }
  img { display: none; }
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

async function firstFrame(contents, signal) {
  while (!signal.aborted && !contents.isDestroyed()) {
    const image = await contents.capturePage(undefined, { stayHidden: true }).catch(() => null);
    if (signal.aborted || contents.isDestroyed()) break;
    if (image && !image.isEmpty()) return image;
    await new Promise(resolve => {
      const resume = () => {
        clearTimeout(timer);
        signal.removeEventListener("abort", resume);
        resolve();
      };
      const timer = setTimeout(resume, 100);
      signal.addEventListener("abort", resume, { once: true });
    });
  }
  throw new Error("preview_not_ready");
}

async function capture(source, origin) {
  const page = source.kind === "page";
  if (page) {
    if (origin !== contentOrigin()) throw new Error("content_origin_unknown");
    if (pageSession?.origin !== origin) {
      // Electron retains sessions by name, so an origin change needs a fresh partition name.
      const name = pageSession ? `butler-preview-page-${crypto.randomUUID()}` : "butler-preview-page";
      const partition = session.fromPartition(name, { cache: false });
      guardPartition(partition, origin, () => {});
      pageSession = { origin, partition };
    }
  }
  const partition = page ? pageSession.partition : textPartition();
  const width = page ? 1280 : 480;
  const host = new BrowserWindow({
    ...outputWindowOptions, width, height: Math.round(width / CARD_ASPECT),
    webPreferences: { ...outputWindowOptions.webPreferences, session: partition, javascript: page },
  });
  const contents = host.webContents;
  const controller = new AbortController();
  let denied = false;
  let timeout;
  try {
    const render = async () => {
      if (page) {
        guardContents(contents, origin, () => { denied = true; });
        await new Promise(resolve => setTimeout(resolve, 0));
        await configureWebSession(partition);
        if (host.isDestroyed()) return null;
        try {
          await loadOutsideNavigation(contents, source.url);
        } catch (error) {
          if (denied) return null;
          throw error;
        }
        if (denied || !allowed(contents.getURL(), origin)) return null;
      } else {
        contents.setWindowOpenHandler(() => ({ action: "deny" }));
        for (const event of ["will-navigate", "will-frame-navigate", "will-redirect"]) {
          contents.on(event, event => event.preventDefault());
        }
        await loadOutsideNavigation(contents, "data:text/html;charset=utf-8," + encodeURIComponent((TEXT_PAGE + source.html).toWellFormed()));
      }
      const image = await firstFrame(contents, controller.signal);
      return page && (denied || !allowed(contents.getURL(), origin)) ? null : image;
    };
    // A render that loses the race may still reject once its window is gone.
    const rendering = render();
    rendering.catch(() => {});
    return await Promise.race([rendering, new Promise((_, reject) => {
      timeout = setTimeout(() => reject(new Error("preview_timeout")), 7500);
    })]);
  } finally {
    controller.abort();
    clearTimeout(timeout);
    if (!host.isDestroyed()) host.destroy();
  }
}

async function fileThumbnail({ url, name }) {
  const response = await fetch(url, { signal: AbortSignal.timeout(10_000), redirect: "error" });
  try {
    if (!response.ok) throw new Error("preview_unavailable");
    if (!response.body || Number(response.headers.get("content-length")) > FILE_LIMIT) return null;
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
    if (!image || image.isEmpty()) return { src: null, unrenderable: true };
    const thumbnail = image.getSize().width > 480 ? image.resize({ width: 480 }) : image;
    const bitmap = thumbnail.toBitmap();
    let alpha = 3;
    while (alpha < bitmap.length && bitmap[alpha] === 255) alpha += 4;
    const transparent = alpha < bitmap.length;
    const bytes = transparent ? thumbnail.toPNG() : thumbnail.toJPEG(80);
    if (!bytes.length) return { src: null, unrenderable: true };
    const path = join(folder, `${key}.${transparent ? "png" : "jpg"}`);
    const mime = transparent ? "image/png" : "image/jpeg";
    const stored = cacheWrites.then(() => storePreview(folder, path, bytes));
    cacheWrites = stored.catch(() => {});
    void stored.then(() => uploadLibraryPreview?.(key, mime, bytes)).catch(() => {});
    await cacheWrites;
    return { src: `data:${mime};base64,${bytes.toString("base64")}` };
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
  const valid = source?.kind === "page" ? origin != null && allowed(source.url, origin)
    : source?.kind === "text" ? typeof source.html === "string" && source.html.length <= 200_000
    : source?.kind === "file" && url?.origin === URL.parse(serverUrl)?.origin && typeof source.name === "string";
  if (typeof key !== "string" || !KEY.test(key) || !valid) throw new Error("invalid_preview");
  if (source.kind === "page" && origin !== contentOrigin()) return Promise.resolve({ src: null });
  if (!inFlight.has(key)) inFlight.set(key, preview(key, source, origin).finally(() => inFlight.delete(key)));
  return inFlight.get(key);
}
