import type { File } from "expo-file-system";
import { ScrollView } from "react-native";
import { WebView, type WebViewMessageEvent } from "react-native-webview";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { CodeBlock, Markdown, Spinner, useTokens } from "@/ds";
import { useAppLocale } from "@/i18n";
import { FileBody } from "./FileBody";
import { fileViewMode } from "./fileTypes";
import { useViewerContent } from "./useViewerContent";
import type { ResultTarget } from "./results";
import { ViewerFailed, ViewerLoading } from "./ViewerStates";

export function ViewerBody({ target, onFile }: { target: Exclude<ResultTarget, { kind: "image" }>; onFile: (file: File) => void }) {
  if (target.kind === "file") {
    const mode = fileViewMode(target.name, target.type, target.mime);
    if (mode === "media" || mode === "archive" || mode === "external") return <FileBody target={target} mode={mode} onFile={onFile} />;
  }
  return <ContentBody target={target} onFile={onFile} />;
}

function ContentBody({ target, onFile }: { target: Exclude<ResultTarget, { kind: "image" }>; onFile: (file: File) => void }) {
  const t = useTokens(), S = getAppCopy(useAppLocale()).settings;
  const { content, setFailed, retry } = useViewerContent(target, t.color("--color-surface-base"));
  const gutter = t.length("--adaptive-page-gutter");
  if (content.status === "loading") return <ViewerLoading />;
  if (content.status === "failed") return <ViewerFailed message={content.message} onRetry={retry} />;
  if (content.status === "tooLarge" && target.kind === "file") return <FileBody target={target} mode="archive" onFile={onFile} />;
  if (content.status === "markdown" || content.status === "text") return <ScrollView contentInsetAdjustmentBehavior="automatic" contentContainerStyle={{ padding: gutter }}>
    {content.status === "markdown" ? <Markdown text={content.text} /> : <CodeBlock code={content.text} />}
  </ScrollView>;
  if (content.status === "web" || content.status === "html") return <WebView source={content.status === "html" ? { html: content.html } : content.source}
    originWhitelist={content.status === "html" ? ["*"] : undefined}
    onMessage={content.status === "html" ? (e: WebViewMessageEvent) => e.nativeEvent.data === "pdf_failed" && setFailed() : undefined} style={{ flex: 1, backgroundColor: t.color("--color-surface-base") }}
    contentInsetAdjustmentBehavior="automatic" startInLoadingState renderLoading={() => <Spinner label={S.sectionState.loading} />} />;
}
