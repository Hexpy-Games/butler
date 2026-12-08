import { strict as assert } from "node:assert";
import { readFileSync } from "node:fs";
import { smokeBriefing, type SmokeBriefing } from "./smoke-briefing.ts";

const contract = JSON.parse(readFileSync(new URL(
  "../../../butler-agent/rust/crates/butler-memory/src/cognition/extraction/contracts-v4.json", import.meta.url,
), "utf8"));

export interface SmokeProviderCalls {
  chat: number; memory: number; memorySpeakers: Set<string>; briefings?: Map<string, SmokeBriefing>;
  smartGroups?: number;
}

// Mirrors butler-e2e/provider/smart_group.rs.
export function smartGroupInput(body: any): Record<string, unknown> | undefined {
  if (body.tools?.length) return undefined;
  const user = Array.isArray(body.input) ? body.input.find((item: any) => item.role === "user") : undefined;
  const content = user?.content;
  const source = typeof body.input === "string" ? body.input
    : typeof content === "string" ? content
    : Array.isArray(content) ? content[0]?.text : undefined;
  if (typeof source !== "string") return undefined;
  try {
    const input: unknown = JSON.parse(source);
    if (!input || typeof input !== "object" || Array.isArray(input)) return undefined;
    const record = input as Record<string, unknown>;
    return typeof record.message === "string" && Array.isArray(record.candidates) ? record : undefined;
  } catch {
    return undefined;
  }
}

/** Same strict synthetic-conversation fixture as butler-e2e/provider/memory.rs. */
export function smokeProviderReply(body: any, prompt: string, answer: string,
  calls: SmokeProviderCalls, observeMeaning?: (input: any) => void, compareContract = true): Response {
  const briefing = smokeBriefing(body);
  const format = body.text?.format;
  let text = answer;
  if (briefing) {
    calls.briefings ??= new Map();
    assert.ok(!calls.briefings.has(briefing.runId), "Repeated synthetic briefing request");
    calls.briefings.set(briefing.runId, briefing);
    text = JSON.stringify(briefing.reply);
  } else {
    assert.ok(JSON.stringify(body).includes(prompt), "Unexpected stub prompt");
    if (format?.name === "memory_meaning_v4") {
      const input = JSON.parse(typeof body.input === "string" ? body.input : body.input[0].content[0].text);
      assert.ok(Array.isArray(input.parts) && input.parts.length > 0, "Missing meaning passages");
      // A published baseline sends its own version's contract.
      if (compareContract) {
        assert.deepEqual(format, { name: "memory_meaning_v4", type: "json_schema", strict: true,
          schema: boundedSchema(contract.meaning_schema, input.parts.length) });
        assert.equal(body.instructions, contract.meaning_instructions);
      }
      assert.ok(input.speaker === "user" || input.speaker === "assistant", "Unexpected meaning source");
      assert.ok(!input.correction, "Unexpected meaning repair");
      observeMeaning?.(input);
      calls.memory++;
      calls.memorySpeakers.add(input.speaker);
      text = JSON.stringify({ status: "processed", entities: [], items: [], attributes: [] });
    } else if (!format?.name && smartGroupInput(body)) {
      calls.smartGroups = (calls.smartGroups ?? 0) + 1;
      text = JSON.stringify({ topic: null, action: "none", target: null });
    } else {
      assert.ok(!format?.name, "Unexpected structured provider request");
      calls.chat++;
    }
  }
  const response = { id: "resp_windows", object: "response", status: "completed", model: "gpt-6-luna",
    output: [{ type: "message", id: "msg_windows", role: "assistant", status: "completed",
      content: [{ type: "output_text", text, annotations: [] }] }],
    usage: { input_tokens: 100, output_tokens: 20, total_tokens: 120 } };
  if (!body.stream) return Response.json(response);
  return new Response(`event: response.completed\ndata: ${JSON.stringify({ type: "response.completed", response })}\n\n`,
    { headers: { "content-type": "text/event-stream" } });
}

function boundedSchema(source: any, passages: number): unknown {
  const schema = structuredClone(source);
  const visit = (value: any) => {
    if (!value || typeof value !== "object") return;
    if (value.properties?.evidence?.items) {
      value.properties.evidence.items = { type: "integer", minimum: 0, maximum: passages - 1 };
    }
    for (const child of Object.values(value)) visit(child);
  };
  visit(schema);
  return schema;
}
