import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStory } from "../../showcase";
import { Typo } from "../../components/Typo";
import { ShellFrameDemo } from "../AdaptiveShell/fixtures/ShellFrameDemo";
import { ArtifactPreview, ArtifactPreviewAudio, ArtifactPreviewFrame, ArtifactPreviewImage, ArtifactPreviewPre, ArtifactPreviewVideo } from "./index";

export const meta: ShowcaseMeta = {
  title: "ArtifactPreview",
  category: "Documents & Artifacts",
  tags: ["artifact", "preview", "image", "pdf", "text"],
  status: "stable",
};

const IMAGE = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='320' height='180' viewBox='0 0 320 180'%3E%3Crect width='320' height='180' fill='%23e9eaec'/%3E%3Cpath d='m40 140 70-70 50 45 35-30 85 55H40Z' fill='%2371767d'/%3E%3Ccircle cx='250' cy='50' r='18' fill='%239a9da2'/%3E%3C/svg%3E";
const PAGE = "data:text/html,%3Cbody style='font:14px system-ui;padding:16px'%3E%3Ch3%3EQuarterly report%3C/h3%3E%3Cp%3EEmbedded preview frame.%3C/p%3E%3C/body%3E";

const AUDIO = "data:audio/wav;base64," +
  "UklGRnwCAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YVgCAACAgICBgYGBgYGAf359fX19fX6AgYOEhYaFhIOBfnx6" +
  "eXh4enx/goWIiYqKiIWCfnp3dXR0dnl9goeLjY+OjIiDfnl0cW9wcnZ8goiNkZOSkIuGf3hybmtrbnN5gYiPlJeXlI+IgHhwa2hn" +
  "am93f4iQlpqbmJOLgnhvaGRjZmtzfYeRmJ2fnJeOhHlvZ2FgYmdwe4aRmqCioJqShntvZl9dXmRteIWRm6KlpJ6ViXxwZV1aW2Bp" +
  "dYKQm6Onp6KZjH9xZVxYWF1mcoCOm6SpqqWckIFzZlxWVVlib32MmqSrrKifk4R1Z1xVU1dfa3qKmKSrrquilod3aVxUUlRcaHeH" +
  "l6Osr62lmYp6a15VUVNaZXSElKKrr66nnI19bV9VUVFYY3GCkqCqr6+pn5CAcGFXUVFWYG5+j52or6+roZODc2RZUlFVXmx8jJum" +
  "ra+ropWGdmdbU1FUXWl5iZikrK6spJeJeWpeVVJVXGh2hpWhqa2rpJmLfG1hWFRVXGZ0g5Gep6uqpJqNf3BkW1ZXXGVygI6ao6io" +
  "pJuPgXRnXllZXWVwfouXoKWmo5uQhHdrYlxbXmVve4iTnKKjoZqRhXpuZmBeYGZveoWQmZ6gn5mRh3xyaWRhY2hveYONlZqdnJiR" +
  "iH51bWhlZmpweIGJkZaZmJWQiIB4cWxpaWxxeH+HjZKVlZKOiIF6dXBubW9zeH6Eio6QkY+Mh4J9eHRycXN1eX6Dh4qMjIuJhoJ+" +
  "e3h2dnd4e36BhIaIiIeGhIJ/fXx7ent8fX+AgoODg4ODgoGAf39/f39/gIA=";
const VIDEO = "data:video/webm;base64," +
  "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";

const PART = "data:text/html,%3Cbody style='margin:0;font:14px system-ui'%3E%3Cdiv style='width:240px;height:96px;box-sizing:border-box;padding:12px;border:1px solid %23d8dce6;border-radius:12px;background:white'%3E%3Cb%3EClipped card%3C/b%3E%3Cp style='margin:6px 0 0'%3EShown at its own size.%3C/p%3E%3C/div%3E%3C/body%3E";

const labels = {
  "en-US": { text: "# Release notes\n\n- Token pages generated from tokens.css\n- States matrix on item pages\n- Motion page with replay", image: "Settings at 375px", frame: "Quarterly report", part: "Clipped card", loading: "Loading the artifact…", failed: "Could not load this artifact." },
  "ko-KR": { text: "# 릴리스 노트\n\n- tokens.css에서 만든 토큰 페이지\n- 항목 페이지의 상태 매트릭스\n- 다시 재생되는 모션 페이지", image: "375px 설정 화면", frame: "분기 보고서", part: "스크랩한 카드", loading: "산출물을 불러오는 중…", failed: "이 산출물을 불러오지 못했습니다." },
} as const;

function text({ locale }: ShowcaseRenderContext) {
  return labels[locale];
}

// ArtifactViewer renders exactly one of these inside ArtifactPreview, by artifact mode and load state.
export const stories: ShowcaseStory[] = [
  { name: "Text", render: (context) => <ArtifactPreview><ArtifactPreviewPre>{text(context).text}</ArtifactPreviewPre></ArtifactPreview> },
  { name: "Image", widths: ["375", "app"], render: (context) => <ArtifactPreview><ArtifactPreviewImage alt={text(context).image} src={IMAGE} /></ArtifactPreview> },
  { name: "Video", widths: ["375", "app"], render: () => <ArtifactPreview><ArtifactPreviewVideo title="Video" aria-label="Video" src={VIDEO} width={320} height={180} /></ArtifactPreview> },
  { name: "Audio", widths: ["375", "app"], render: () => <ArtifactPreview><ArtifactPreviewAudio title="Audio" aria-label="Audio" src={AUDIO} /></ArtifactPreview> },
  { name: "Frame (PDF, HTML)", render: (context) => <ArtifactPreview><ArtifactPreviewFrame src={PAGE} title={text(context).frame} /></ArtifactPreview> },
  // A scrap opens at the clipped part's own size (intrinsicSize), sandboxed with no scripts.
  { name: "Frame at its own size", widths: ["375", "app"], render: (context) => <ArtifactPreview><ArtifactPreviewFrame src={PART} title={text(context).part} sandbox="" intrinsicSize={{ width: 240, height: 96 }} /></ArtifactPreview> },
  {
    name: "Loading and failed",
    states: ["loading", "error"],
    render: (context) => (
      <>
        <ArtifactPreview><Typo.Caption>{text(context).loading}</Typo.Caption></ArtifactPreview>
        <ArtifactPreview><Typo.Caption>{text(context).failed}</Typo.Caption></ArtifactPreview>
      </>
    ),
  },
  // surface="page": a docked file viewer in the split's right slot is the reading page; the preview draws no box
  // and scrolls with the viewer. PageContainer's gutter plus Box padding give the 48px reading insets.
  {
    name: "Page surface: markdown in a docked viewer",
    widths: ["app", "wide"],
    render: ({ locale }) => <ShellFrameDemo locale={locale} frame="cards" view="file" file="markdown" fileTabs width={1440} height={900} />,
  },
  {
    name: "Page surface: code file",
    widths: ["app", "wide"],
    render: ({ locale }) => <ShellFrameDemo locale={locale} frame="cards" view="file" file="code" width={1440} height={900} />,
  },
  {
    // The image sits frameless on the page, keeping its own corner radius.
    name: "Page surface: image, frameless",
    widths: ["app", "wide"],
    render: ({ locale }) => <ShellFrameDemo locale={locale} frame="cards" view="file" file="image" width={1440} height={900} />,
  },
  {
    // fill: a page Butler made (or an HTML file, a PDF) takes the whole pane, edge to edge, and scrolls itself.
    name: "Page surface fill: a page in a docked viewer",
    widths: ["app", "wide"],
    render: ({ locale }) => <ShellFrameDemo locale={locale} frame="cards" view="file" file="page" width={1440} height={900} />,
  },
];
