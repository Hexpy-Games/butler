import { expect, test } from "bun:test";
import { grantKind, grantTargetText, groupGrants, type GrantRecord } from "./permission-grants.ts";

// test-category: pure-logic
test("groupGrants retains references and conversations for a shared approval", () => {
  const records: GrantRecord[] = ["first", "second"].map((session_id, index) => ({
    grant_ref: `grant-${session_id}`, session_id, capability: "write_file", target: "/workspace/report.txt",
    cwd: null, scope: "always", session_title: session_id, project_id: null, project_name: null,
    workspace_path: "/workspace", created_at: `2026-01-0${index + 1}T00:00:00Z`,
  }));
  const rows = groupGrants(records);
  expect(rows).toHaveLength(1);
  expect(rows[0]!.kind).toBe("fileWrite");
  expect(grantKind("read_file")).toBe("fileRead");
  expect(grantKind("browser_act")).toBe("browser");
  expect(grantKind("preview_start")).toBe("preview");
  expect(grantTargetText("browser:signed_out:store.example", "Signed in")).toBe("store.example");
  expect(grantTargetText("browser:signed_in:store.example", "Signed in")).toBe("store.example · Signed in");
  expect(grantTargetText("https://store.example/cart\nhttps://pay.example/checkout", "Signed in")).toBe("https://store.example/cart\nhttps://pay.example/checkout");
  expect(grantTargetText("localhost:5173", "Signed in")).toBe("localhost:5173");
  expect(rows[0]!.refs).toEqual(records.map(({ grant_ref, session_id }) => ({ grant_ref, session_id })));
  expect([...rows[0]!.places.keys()]).toEqual(["first", "second"]);
  expect(rows[0]!.createdAt).toBe(records[1]!.created_at);
});
