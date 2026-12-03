export type ViewMode = "image" | "html" | "pdf" | "markdown" | "text" | "media" | "archive" | "external";

// The result cap before it was raised: files that opened in the app before still do.
export const IN_APP_VIEW_MAX = 10 * 1024 * 1024;
export function exceedsInAppView(length: number): boolean { return length > IN_APP_VIEW_MAX; }

const FILE_TYPES: Record<string, readonly [ViewMode, string]> = {
  ".png": ["image", "image/png"],
  ".jpg": ["image", "image/jpeg"],
  ".jpeg": ["image", "image/jpeg"],
  ".webp": ["image", "image/webp"],
  ".gif": ["image", "image/gif"],
  ".svg": ["image", "image/svg+xml"],
  ".html": ["html", "text/html"],
  ".htm": ["html", "text/html"],
  ".pdf": ["pdf", "application/pdf"],
  ".md": ["markdown", "text/markdown"],
  ".markdown": ["markdown", "text/markdown"],
  ".txt": ["text", "text/plain"],
  ".log": ["text", "text/plain"],
  ".csv": ["text", "text/csv"],
  ".tsv": ["text", "text/tab-separated-values"],
  ".json": ["text", "application/json"],
  ".xml": ["text", "application/xml"],
  ".yaml": ["text", "application/yaml"],
  ".yml": ["text", "application/yaml"],
  ".jsonl": ["text", "text/plain"],
  ".toml": ["text", "text/plain"],
  ".ini": ["text", "text/plain"],
  ".conf": ["text", "text/plain"],
  ".env": ["text", "text/plain"],
  ".properties": ["text", "text/plain"],
  ".sql": ["text", "text/plain"],
  ".diff": ["text", "text/plain"],
  ".patch": ["text", "text/plain"],
  ".srt": ["text", "text/plain"],
  ".vtt": ["text", "text/plain"],
  ".tex": ["text", "text/plain"],
  ".css": ["text", "text/plain"],
  ".scss": ["text", "text/plain"],
  ".go": ["text", "text/plain"],
  ".java": ["text", "text/plain"],
  ".js": ["text", "text/plain"],
  ".jsx": ["text", "text/plain"],
  ".mjs": ["text", "text/plain"],
  ".cjs": ["text", "text/plain"],
  ".ts": ["text", "text/plain"],
  ".tsx": ["text", "text/plain"],
  ".kt": ["text", "text/plain"],
  ".kts": ["text", "text/plain"],
  ".py": ["text", "text/plain"],
  ".rs": ["text", "text/plain"],
  ".rb": ["text", "text/plain"],
  ".php": ["text", "text/plain"],
  ".swift": ["text", "text/plain"],
  ".c": ["text", "text/plain"],
  ".h": ["text", "text/plain"],
  ".cc": ["text", "text/plain"],
  ".cpp": ["text", "text/plain"],
  ".hpp": ["text", "text/plain"],
  ".cs": ["text", "text/plain"],
  ".m": ["text", "text/plain"],
  ".sh": ["text", "text/plain"],
  ".bash": ["text", "text/plain"],
  ".zsh": ["text", "text/plain"],
  ".ps1": ["text", "text/plain"],
  ".bat": ["text", "text/plain"],
  ".lua": ["text", "text/plain"],
  ".dart": ["text", "text/plain"],
  ".r": ["text", "text/plain"],
  ".scala": ["text", "text/plain"],
  ".vue": ["text", "text/plain"],
  ".svelte": ["text", "text/plain"],
  ".gradle": ["text", "text/plain"],
  ".graphql": ["text", "text/plain"],
  ".proto": ["text", "text/plain"],
  ".mp4": ["media", "video/mp4"],
  ".m4v": ["media", "video/mp4"],
  ".mov": ["media", "video/quicktime"],
  ".3gp": ["media", "video/3gpp"],
  ".webm": ["media", "video/webm"],
  ".mkv": ["media", "video/x-matroska"],
  ".mp3": ["media", "audio/mpeg"],
  ".m4a": ["media", "audio/mp4"],
  ".aac": ["media", "audio/aac"],
  ".wav": ["media", "audio/wav"],
  ".flac": ["media", "audio/flac"],
  ".ogg": ["media", "audio/ogg"],
  ".oga": ["media", "audio/ogg"],
  ".opus": ["media", "audio/opus"],
  ".zip": ["archive", "application/zip"],
  ".7z": ["archive", "application/x-7z-compressed"],
  ".rar": ["archive", "application/vnd.rar"],
  ".tar": ["archive", "application/x-tar"],
  ".gz": ["archive", "application/gzip"],
  ".tgz": ["archive", "application/gzip"],
  ".doc": ["external", "application/msword"],
  ".docx": ["external", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"],
  ".xls": ["external", "application/vnd.ms-excel"],
  ".xlsx": ["external", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"],
  ".ppt": ["external", "application/vnd.ms-powerpoint"],
  ".pptx": ["external", "application/vnd.openxmlformats-officedocument.presentationml.presentation"],
  ".odt": ["external", "application/vnd.oasis.opendocument.text"],
  ".ods": ["external", "application/vnd.oasis.opendocument.spreadsheet"],
  ".odp": ["external", "application/vnd.oasis.opendocument.presentation"],
  ".rtf": ["external", "application/rtf"],
  ".hwp": ["external", "application/x-hwp"],
  ".hwpx": ["external", "application/hwp+zip"],
  ".pages": ["external", "application/vnd.apple.pages"],
  ".numbers": ["external", "application/vnd.apple.numbers"],
  ".key": ["external", "application/vnd.apple.keynote"],
  ".epub": ["external", "application/epub+zip"],
  ".heic": ["external", "image/heic"],
  ".heif": ["external", "image/heif"],
  ".bmp": ["external", "image/bmp"],
  ".tif": ["external", "image/tiff"],
  ".tiff": ["external", "image/tiff"],
};

export function extension(value?: string): string {
  const name = value?.trim().toLocaleLowerCase("en-US").split(/[/\\]/u).pop() ?? "";
  const index = name.lastIndexOf(".");
  return index >= 0 ? name.slice(index) : "";
}

/** A server MIME worth using, or undefined: octet-stream says nothing. */
function usable(mime?: string): string | undefined {
  const value = mime?.split(";")[0]?.trim().toLowerCase();
  return value && value !== "application/octet-stream" ? value : undefined;
}

/** Extension first; then the server's MIME; then the artifact kind; then the OS. */
export function fileViewMode(name: string, kind?: string, mime?: string): ViewMode {
  const known = FILE_TYPES[extension(name)];
  if (known) return known[0];
  const type = usable(mime);
  const byMime = Object.values(FILE_TYPES).find(([, value]) => value === type);
  if (byMime) return byMime[0];
  if (type && /^(video|audio)\//.test(type)) return "media";
  if (type?.startsWith("text/")) return "text";
  if (type) return "external";
  if (kind === "image") return "image";
  if (kind === "report") return "pdf";
  if (kind === "code" || kind === "csv_file" || kind === "table_file" || kind === "document") return "text";
  return "external";
}

export function fileMime(name: string, mime?: string): string {
  return FILE_TYPES[extension(name)]?.[1] ?? usable(mime) ?? "application/octet-stream";
}

const NAME_LIMIT = 60; // code points; at most 240 UTF-8 bytes, so any name plus a known extension fits a 255-byte path segment

/** The file's own name as one path segment. A name without a known extension gets the one its MIME implies: iOS picks a viewer by extension. */
export function diskName(name: string, mime?: string): string {
  const base = name.trim().split(/[/\\]/u).pop()?.trim() ?? "";
  const safe = base && base !== "." && base !== ".." ? base : "file";
  const known = FILE_TYPES[extension(safe)] ? extension(safe) : "";
  const type = usable(mime);
  const ext = known ? safe.slice(-known.length)
    : Object.entries(FILE_TYPES).find(([, [, value]]) => value === type)?.[0] ?? "";
  const stem = known ? safe.slice(0, -known.length) : safe;
  return [...stem].slice(0, NAME_LIMIT).join("") + ext;
}

export const OPENED_FILE_TTL_MS = 24 * 60 * 60 * 1000;
/** Opened-file directories are named `<epoch ms>-<uuid>`. */
export function openedFileExpired(directory: string, now: number): boolean {
  const at = Number.parseInt(directory, 10);
  return !Number.isFinite(at) || now - at > OPENED_FILE_TTL_MS;
}
