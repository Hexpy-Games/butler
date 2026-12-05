// test-category: pure-logic
import { expect, test } from "bun:test";
import type { LibraryItem } from "../../../butler-protocol/src/index.ts";
import { artifactMeta } from "./artifactMeta";

const now = new Date(2026, 11, 30, 12);
const capturedAt = new Date(2026, 11, 28, 12).toISOString();
const item: LibraryItem = { id: "artifact", kind: "document", type: "image", title: "Picture", url: "", capturedAt };

test("uppercases the file extension", () => {
  expect(artifactMeta({ ...item, file: {
    file_id: "picture", kind: "image", mime_type: "image/png", safe_name: "picture.png",
    size_bytes: 1, sha256: "hash", url: "/picture", created_at: capturedAt,
  } }, "ko-KR", now)).toBe("PNG · 12. 28.");
});

test("labels output pages HTML", () => {
  expect(artifactMeta({ ...item, kind: "output", type: "page" }, "en-US", now)).toBe("HTML · 12/28");
});

test("uses the localized kind without an extension", () => {
  expect(artifactMeta(item, "ko-KR", now)).toBe("이미지 · 12. 28.");
});

test("omits the current year", () => {
  expect(artifactMeta(item, "en-US", now)).toBe("Image · 12/28");
});

test("includes another year from the updated timestamp", () => {
  const updatedAt = new Date(2025, 11, 29, 12).toISOString();
  expect(artifactMeta({ ...item, updatedAt }, "en-US", now)).toBe("Image · 12/29/2025");
});
