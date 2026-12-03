// test-category: pure-logic
import { expect, test } from "bun:test";
import type { MessageFileRef, SessionArtifactSummary } from "../../../butler-protocol/src/index.ts";
import { diskName, exceedsInAppView, fileMime, fileViewMode, IN_APP_VIEW_MAX, OPENED_FILE_TTL_MS, openedFileExpired } from "./fileTypes";
import { mediaProgress, mediaTime, skipTarget } from "./playback";
import { artifactTarget, messageResults, resultDescription, sessionResults } from "./results";

test("mediaTime", () => {
  expect(mediaTime(0)).toBe("0:00");
  expect(mediaTime(65.9)).toBe("1:05");
  expect(mediaTime(3723)).toBe("1:02:03");
  expect(mediaTime(NaN)).toBe("0:00");
});

test("skipTarget", () => {
  expect(skipTarget(5, -10, 100)).toBe(0);
  expect(skipTarget(95, 10, 100)).toBe(100);
  expect(skipTarget(50, 10, 100)).toBe(60);
});

test("mediaProgress", () => {
  expect(mediaProgress(50, 100)).toBe(50);
  expect(mediaProgress(5, 0)).toBe(0);
});

test("exceedsInAppView", () => {
  expect(exceedsInAppView(IN_APP_VIEW_MAX)).toBe(false);
  expect(exceedsInAppView(IN_APP_VIEW_MAX + 1)).toBe(true);
  expect(exceedsInAppView(0)).toBe(false);
  expect(exceedsInAppView(NaN)).toBe(false);
});

test("fileViewMode", () => {
  expect(fileViewMode("report.PDF")).toBe("pdf");
  expect(fileViewMode("notes.md")).toBe("markdown");
  expect(fileViewMode("main.rs")).toBe("text");
  expect(fileViewMode("page.html")).toBe("html");
  expect(fileViewMode("photo.webp")).toBe("image");
  expect(fileViewMode("a.zip")).toBe("archive");
  expect(fileViewMode("summary", "report")).toBe("pdf");
  expect(fileViewMode("data", "csv_file")).toBe("text");
  expect(fileViewMode("보고서 최종.docx", "document")).toBe("external");
  expect(fileViewMode("clip.mp4", "report")).toBe("media");
  expect(fileViewMode("a.mp3", "file", "application/octet-stream")).toBe("media");
  expect(fileViewMode("main.ts", "file", "video/mp2t")).toBe("text");
  expect(fileViewMode("clip", "file", "video/mp4")).toBe("media");
  expect(fileViewMode("data", "document", "application/msword")).toBe("external");
  expect(fileViewMode("blob", "file", "application/octet-stream")).toBe("external");
});

test("file names and MIME", () => {
  expect(fileMime("보고서 최종.xlsx", "application/octet-stream"))
    .toBe("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
  expect(fileMime("x", "application/octet-stream")).toBe("application/octet-stream");
  expect(diskName("docs/보고서 최종.PPTX")).toBe("보고서 최종.PPTX");
  expect(diskName("clip", "video/mp4")).toBe("clip.mp4");
  expect(diskName("..")).toBe("file");
  const name = diskName("가".repeat(120) + ".docx");
  expect(name.endsWith(".docx")).toBe(true);
  expect(new TextEncoder().encode(name).byteLength).toBeLessThanOrEqual(255);
});

test("openedFileExpired", () => {
  const now = Date.now();
  expect(openedFileExpired(`${now}-uuid`, now)).toBe(false);
  expect(openedFileExpired(`${now - OPENED_FILE_TTL_MS - 1}-uuid`, now)).toBe(true);
  expect(openedFileExpired("uuid", now)).toBe(true);
});

test("artifactTarget", () => {
  expect(artifactTarget({ kind: "web", id: "o1", title: "Page", created_at: "" })).toEqual({ kind: "output", id: "o1", title: "Page" });
  expect(artifactTarget({ kind: "image", id: "i1", file_id: "f1", title: "x.png", created_at: "" }))
    .toEqual({ kind: "image", path: "/message-files/f1", name: "x.png", title: "x.png" });
  expect(artifactTarget({ kind: "file", id: "f2", title: "x.zip", created_at: "" })).toBeNull();
});

test("messageResults", () => {
  const a: SessionArtifactSummary = { id: "A", kind: "file", title: "a.txt", created_at: "", deliverable: true };
  const b: SessionArtifactSummary = { ...a, id: "B", deliverable: false };
  const file: MessageFileRef = { file_id: "f1", kind: "text", mime_type: "text/plain", safe_name: "a.txt", size_bytes: 1, sha256: "hash", url: "/message-files/f1", created_at: "" };
  expect(messageResults({ artifacts: [a, b], attachments: [{ ...file, source_label: "ws" }] })).toEqual([a]);
  expect(messageResults({ artifacts: [], attachments: [file, { ...file, file_id: "f2" }] }).map(item => item.id))
    .toEqual(["artifact-f1", "artifact-f2"]);
});

test("sessionResults and resultDescription", () => {
  const older: SessionArtifactSummary = { id: "old", kind: "file", title: "a.pdf", source_label: "a.pdf", sha256: "hash", created_at: "2026-01-01", deliverable: true };
  const newer = { ...older, id: "new", created_at: "2026-01-03" };
  const middle = { ...older, id: "middle", source_label: "b.pdf", created_at: "2026-01-02" };
  expect(sessionResults([older, middle, { ...older, id: "hidden", deliverable: false }], [
    { id: "message", role: "assistant", text: "", artifacts: [newer] },
  ])).toEqual([newer, middle]);
  expect(resultDescription("a.pdf", 1536)).toBe("PDF · 1.5 KB");
});
