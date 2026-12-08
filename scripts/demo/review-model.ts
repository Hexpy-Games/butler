import { parseArgs } from "node:util";
import { DEMO_MODEL, GENERIC_REPLIES, SEED_CHATS } from "./review-content.ts";

const { values } = parseArgs({ args: Bun.argv.slice(2), options: { port: { type: "string" } } });
const port = Number(values.port);
if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error("Specify --port <n>");

function streamReply(base: { id: string; created: number; model: string }, reply: string): Response {
  const chunk = (delta: object, finishReason: string | null) => `data: ${JSON.stringify({
    ...base,
    object: "chat.completion.chunk",
    system_fingerprint: "fp_review_demo",
    choices: [{ index: 0, delta, finish_reason: finishReason }],
  })}\n\n`;
  const frames = [
    chunk({ role: "assistant", content: "" }, null),
    ...(reply.match(/[^ ]* |[^ ]+$/g) ?? []).map((word) => chunk({ content: word }, null)),
    chunk({}, "stop"),
    "data: [DONE]\n\n",
  ];
  const encoder = new TextEncoder();
  let index = 0;
  const stream = new ReadableStream({
    async pull(controller) {
      await Bun.sleep(30);
      controller.enqueue(encoder.encode(frames[index++]));
      if (index === frames.length) controller.close();
    },
  });
  return new Response(stream, { headers: { "content-type": "text/event-stream", "cache-control": "no-cache" } });
}

Bun.serve({
  hostname: "127.0.0.1",
  port,
  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (request.method === "GET" && path === "/api/tags") {
      return Response.json({ models: [{
        name: DEMO_MODEL,
        model: DEMO_MODEL,
        modified_at: "2025-05-04T17:37:44.706015396-07:00",
        size: 2_019_393_189,
        digest: "a80c4f17acd55265feec403c7aef86be0c25983ab279d83f3bcd3abbcb5b8b72",
        details: { parent_model: "", format: "gguf", family: "llama", families: ["llama"], parameter_size: "3.2B", quantization_level: "Q4_K_M" },
      }] });
    }
    if (request.method === "GET" && path === "/v1/models") {
      return Response.json({ object: "list", data: [{ id: DEMO_MODEL, object: "model", owned_by: "organization_owner" }] });
    }
    if (request.method !== "POST" || path !== "/v1/chat/completions") {
      return Response.json({ error: { message: "not found" } }, { status: 404 });
    }

    const body = await request.json().catch(() => null);
    if (!Array.isArray(body?.messages)) {
      return Response.json({ error: { message: "Invalid chat completion body", type: "invalid_request_error" } }, { status: 400 });
    }
    const content = body.messages.findLast((message) => message?.role === "user")?.content;
    const prompt = typeof content === "string" ? content : Array.isArray(content) ? content
      .filter((part) => part?.type === "text" && typeof part.text === "string")
      .map((part) => part.text).join("") : "";
    // Chat turns carry tools; background requests (titles, grouping) don't and get the user's first words back.
    const background = !Array.isArray(body.tools) || body.tools.length === 0;
    const seed = SEED_CHATS.find(({ prompt: text }) => prompt.includes(text));
    const replies = /[\uAC00-\uD7A3]/u.test(prompt) ? GENERIC_REPLIES.ko : GENERIC_REPLIES.en;
    const reply = background
      ? seed?.title ?? prompt.trim().split("\n").at(-1)!.split(/\s+/).slice(0, 8).join(" ")
      : seed?.reply ?? replies[Math.floor(Math.random() * replies.length)];
    const base = {
      id: `chatcmpl-${crypto.randomUUID()}`,
      created: Math.floor(Date.now() / 1000),
      model: typeof body.model === "string" ? body.model : DEMO_MODEL,
    };
    if (body.stream === true) return streamReply(base, reply);
    return Response.json({
      ...base,
      object: "chat.completion",
      choices: [{ index: 0, message: { role: "assistant", content: reply }, finish_reason: "stop" }],
      usage: { prompt_tokens: 12, completion_tokens: 9, total_tokens: 21 },
    });
  },
});
