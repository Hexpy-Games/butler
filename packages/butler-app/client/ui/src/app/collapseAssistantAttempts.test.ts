// test-category: pure-logic
import { expect, test } from "bun:test";
import type { MessageRecord } from "./types";
import { collapseAssistantAttempts } from "./utils";

test("a later accepted user turn supersedes earlier failures, including attached notices", () => {
  const messages: MessageRecord[] = [
    { id: "failure-1", role: "assistant", turn_id: "T1", status: "failed", safe_error_code: "provider_error", text: "" },
    { id: "user-2", role: "user", turn_id: "T2", status: "delivered", text: "Follow-up" },
    { id: "failure-2", role: "assistant", turn_id: "T2", status: "failed", safe_error_code: "provider_error", text: "" },
    { id: "pending-user", role: "user", status: "pending", text: "Pending follow-up" },
  ];
  const collapsed = collapseAssistantAttempts(messages);
  const firstFailure = collapsed.find((message) => message.id === "failure-1");
  expect(firstFailure?.superseded).toBe(true);
  const streamed = [...messages.slice(0, 3), { ...messages[3]!, text: "Pending follow-up." }];
  expect(collapseAssistantAttempts(streamed).find((message) => message.id === "failure-1")).toBe(firstFailure);
  expect(collapsed.find((message) => message.id === "failure-2")!.superseded).not.toBe(true);

  const partial: MessageRecord = {
    id: "partial-1", role: "assistant", turn_id: "T1", status: "delivered", incomplete: true, text: "Partial answer",
  };
  const withPartial = collapseAssistantAttempts([partial, ...messages]);
  expect(withPartial.find((message) => message.id === partial.id)?.failure_notice?.superseded).toBe(true);
});
