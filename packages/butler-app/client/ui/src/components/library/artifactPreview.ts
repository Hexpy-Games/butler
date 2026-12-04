import { createElement, useEffect, useState } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api } from "@/app/api";
import type { LibraryPreviewSource } from "../browser/browserBridge";
import type { LibraryItem } from "../browser/libraryStore";
import { messageFileUrl } from "../conversation/messageMedia";
import { readDocument } from "../documents/documentApi";
const previews = new Map<string, string>();
const pending = new Map<string, Promise<string | undefined>>();
const failed = new Set<string>();
/** The file's signed URL while it is still valid; a later listing brings a fresh one. */
function signedUrl(file: LibraryItem["file"]) {
  const url = file ? messageFileUrl(file) : "#";
  const expires = Number(URL.parse(url, location.href)?.searchParams.get("expires"));
  return expires * 1000 > Date.now() ? url : undefined;
}
async function readFileText(url: string) {
  const response = await fetch(url);
  if (!response.ok || !response.body) throw new Error("preview_unavailable");
  const reader = response.body.getReader(), decoder = new TextDecoder();
  let remaining = 64 * 1024, text = "";
  try {
    while (remaining > 0) {
      const { done, value } = await reader.read();
      if (done) break;
      const chunk = value.subarray(0, remaining);
      text += decoder.decode(chunk, { stream: true });
      remaining -= chunk.length;
    }
    return text + decoder.decode();
  } finally { await reader.cancel().catch(() => {}); }
}
async function previewSource(item: LibraryItem, kind: LibraryPreviewSource["kind"], mime: string): Promise<LibraryPreviewSource> {
  const file = item.file;
  if (kind === "page") {
    const view = await api<{ url: string; expires_at?: number }>(item.output ? `/outputs/${item.output}/view` : `/message-files/${encodeURIComponent(file!.file_id)}/view`);
    const url = new URL(view.url);
    const expiresAt = view.expires_at ?? NaN;
    if (!["http:", "https:"].includes(url.protocol) || url.origin === location.origin
      || (!item.output && (!Number.isFinite(expiresAt) || expiresAt * 1000 <= Date.now()))) throw new Error("output_origin_refused");
    return { kind, url: view.url };
  }
  if (kind === "file") return { kind, url: signedUrl(file)!, name: file!.safe_name };
  const doc = item.kind === "doc";
  const text = (doc ? (await readDocument(item.id)).body : await readFileText(signedUrl(file)!)).slice(0, 6000);
  const markdown = doc || mime === "text/markdown" || /\.(md|markdown)$/i.test(file?.safe_name ?? "");
  const element = document.createElement(markdown ? "div" : "pre");
  if (!markdown) { element.textContent = text; return { kind, html: element.outerHTML }; }
  const root = createRoot(element);
  try {
    flushSync(() => root.render(createElement(ReactMarkdown, { remarkPlugins: [remarkGfm], skipHtml: true, disallowedElements: ["img"], children: text })));
    return { kind, html: element.innerHTML };
  } finally { root.unmount(); }
}
export function useArtifactPreview(item: LibraryItem): string | undefined {
  const request = window.butlerBrowser?.libraryPreview;
  const mime = item.file?.mime_type?.split(";")[0].trim().toLowerCase() ?? "";
  const kind = item.type === "page" ? "page" : item.kind === "doc" || (mime.startsWith("text/") && mime !== "text/html") || mime === "application/json" ? "text" : "file";
  const version = item.file?.sha256 ?? (item.rev !== undefined ? `rev:${item.rev}` : item.capturedAt);
  const ready = item.type && request && (kind === "page" || item.kind === "doc" || signedUrl(item.file));
  const identity = ready ? `${item.id}\n${version}\n${kind}` : undefined;
  const [preview, setPreview] = useState<{ identity: string; src: string }>();
  useEffect(() => {
    if (!identity || !request) return;
    let active = true;
    void crypto.subtle.digest("SHA-256", new TextEncoder().encode(identity)).then(async digest => {
      const key = Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, "0")).join("");
      if (!active || failed.has(key)) return;
      if (!previews.has(key) && !pending.has(key)) {
        const result = previewSource(item, kind, mime).then(source => request({ key, source })).catch(() => undefined);
        pending.set(key, result.then(result => {
          pending.delete(key);
          if (result?.src) previews.set(key, result.src);
          else if (result?.unrenderable === true) failed.add(key);
          if (previews.size > 300) previews.delete(previews.keys().next().value!);
          return result?.src ?? undefined;
        }));
      }
      const src = previews.get(key) ?? await pending.get(key);
      if (active && src) setPreview({ identity, src });
    }).catch(() => {});
    return () => { active = false; };
  }, [identity, item, kind, mime, request]);
  return preview?.identity === identity ? preview?.src : undefined;
}
