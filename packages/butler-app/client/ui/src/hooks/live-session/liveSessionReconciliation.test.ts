// test-category: race
/// <reference types="bun" />

import { expect, test } from "bun:test";
import { createLiveSessionReconciliation } from "./liveSessionReconciliation.ts";
import { flushMicrotasks } from "./liveSessionTestClock.ts";

test("a refresh requested before the active chat's view loads runs once after it loads", async () => {
  const refreshedSessionIds: string[] = [];
  const state = {
    activeChatId: "general",
    sessionView: null as { session_id: string } | null,
    refreshSessionView(sessionId: string) {
      refreshedSessionIds.push(sessionId);
      return Promise.resolve();
    },
  };
  const reconciliation = createLiveSessionReconciliation({ getState: () => state }, () => "general");

  reconciliation.requestRefresh();
  expect(refreshedSessionIds).toEqual([]);

  state.sessionView = { session_id: "general" };
  reconciliation.sessionViewChanged();
  await flushMicrotasks();
  expect(refreshedSessionIds).toEqual(["general"]);

  reconciliation.sessionViewChanged();
  await flushMicrotasks();
  expect(refreshedSessionIds).toEqual(["general"]);
});
