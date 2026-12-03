// test-category: pure-logic
import { expect, test } from "bun:test";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { initiatedActionText, patternMetaText } from "./initiated";

test("initiatedActionText formats daily and weekdays schedules in Korean and English, with the date only when starting", () => {
  const ko = getAppCopy("ko-KR");
  const en = getAppCopy("en-US");
  const now = new Date("2026-12-04T00:00:00Z");
  const daily = { type: "daily", time: "07:50" } as const;
  const weekdays = { type: "weekdays", time: "07:50" } as const;

  expect(initiatedActionText(ko, "ko-KR", "요약", daily, "Asia/Seoul", true, undefined, now))
    .toBe("예약 작업 · 매일 오전 7:50 · 요약 · 12월 5일부터 · 대화로 받아요");
  expect(initiatedActionText(ko, "ko-KR", "요약", weekdays, "Asia/Seoul", false, undefined, now))
    .toBe("예약 작업 · 평일 오전 7:50 · 요약 · 대화로 받아요");
  expect(initiatedActionText(en, "en-US", "Summary", daily, "Asia/Seoul", false, undefined, now))
    .toBe("Schedule · Daily at 7:50 AM · Summary · In Chats");
  expect(initiatedActionText(en, "en-US", "Summary", weekdays, "Asia/Seoul", true, undefined, now))
    .toBe("Schedule · Weekdays at 7:50 AM · Summary · From Dec 7 · In Chats");
});

test("patternMetaText switches to weeks at 14 days and months at 9 weeks", () => {
  const copy = getAppCopy("en-US");
  const now = new Date("2026-12-01T00:00:00Z");
  const evidence = { count: 3, last_at: "2026-12-01T00:00:00Z" };

  expect(patternMetaText(copy, { ...evidence, first_at: "2026-11-18T00:00:00Z" }, now)).toBe("Last 13 days · 3 times");
  expect(patternMetaText(copy, { ...evidence, first_at: "2026-11-17T00:00:00Z" }, now)).toBe("Last 2 weeks · 3 times");
  expect(patternMetaText(copy, { ...evidence, first_at: "2026-09-30T00:00:00Z" }, now)).toBe("Last 8 weeks · 3 times");
  expect(patternMetaText(copy, { ...evidence, first_at: "2026-09-29T00:00:00Z" }, now)).toBe("Last 2 months · 3 times");
});
