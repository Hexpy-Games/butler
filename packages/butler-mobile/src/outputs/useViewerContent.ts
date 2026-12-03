import { useEffect, useState } from "react";
import { Platform } from "react-native";
import { GatewayError } from "../../../butler-protocol/src/client/index.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { contentUri, fileSource } from "@/connection/access";
import { useConversation } from "@/conversation/live";
import { useAppLocale, useMobileCopy } from "@/i18n";
import { downloadFile, readFileText } from "./fileAccess";
import { exceedsInAppView, fileViewMode } from "./fileTypes";
import type { ResultTarget } from "./results";
import { loadPdfjs } from "./pdfjsAssets";
import { pdfPage } from "./pdfPage";

type ViewerContent =
  | { status: "loading" }
  | { status: "tooLarge" }
  | { status: "failed"; message: string }
  | { status: "markdown" | "text"; text: string }
  | { status: "web"; source: { uri: string; headers?: Record<string, string> } }
  | { status: "html"; html: string };

export function useViewerContent(target: Exclude<ResultTarget, { kind: "image" }>, background: string) {
  const { access, client } = useConversation();
  const app = getAppCopy(useAppLocale()), M = useMobileCopy();
  const [content, setContent] = useState<ViewerContent>({ status: "loading" });
  const [attempt, setAttempt] = useState(0);
  const { kind, title } = target;
  const id = target.kind === "url" ? target.url : target.id;
  const name = target.kind === "file" ? target.name : undefined;
  const type = target.kind === "file" ? target.type : undefined;
  const mime = target.kind === "file" ? target.mime : undefined;
  useEffect(() => {
    if (!access) return;
    const controller = new AbortController();
    let closed = false;
    setContent({ status: "loading" });
    const load = async (): Promise<ViewerContent> => {
      if (kind === "url") return { status: "web", source: { uri: id } };
      if (kind === "doc") {
        const { body } = await client!.request<{ body: string }>(`/documents/${encodeURIComponent(id)}`);
        return { status: "markdown", text: body };
      }
      if (kind === "output") {
        const { url } = await client!.request<{ url: string }>(`/outputs/${encodeURIComponent(id)}/view`);
        return { status: "web", source: { uri: contentUri(access, url) } };
      }
      const mode = fileViewMode(name!, type, mime), path = `/message-files/${encodeURIComponent(id)}`;
      if (mode === "markdown" || mode === "text") {
        const text = await readFileText(access, path, controller.signal);
        if (text === undefined) {
          controller.abort();
          return { status: "tooLarge" };
        }
        return { status: mode, text };
      }
      if (mode === "image") return { status: "web", source: fileSource(access, path) };
      if (mode === "pdf") {
        if (Platform.OS === "ios") return { status: "web", source: fileSource(access, path) };
        const file = await downloadFile(access, path, name!, mime, controller.signal);
        if (exceedsInAppView(file.size ?? 0)) return { status: "tooLarge" };
        const data = await file.base64();
        return { status: "html", html: pdfPage({ ...(await loadPdfjs()), data, background }) };
      }
      const { url } = await client!.request<{ url: string }>(`${path}/view`);
      return { status: "web", source: { uri: contentUri(access, url) } };
    };
    void load().then(value => { if (!closed) setContent(value); }).catch(error => {
      if (!closed) setContent({ status: "failed", message: error instanceof GatewayError && error.code === "content_host_required"
        ? app.artifacts.contentHostRequired : M.outputs.loadFailed });
    });
    return () => { closed = true; controller.abort(); };
  }, [kind, id, title, name, type, mime, client, access, background, app.artifacts.contentHostRequired, M.outputs.loadFailed, attempt]);
  return { content, setFailed: () => setContent({ status: "failed", message: M.outputs.loadFailed }), retry: () => setAttempt(n => n + 1) };
}
