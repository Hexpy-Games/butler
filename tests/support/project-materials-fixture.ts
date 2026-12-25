// Seeds one project with delivered files, documents, published pages and
// attached files through the real agent; deliveries go through the stub model.
import type { NativeAppServerHandle, StubModelRequest } from "./native-app-server.ts";
import { uploadFixture } from "./attachment-fixtures.ts";

export interface ProjectMaterialsContent {
  project: string;
  chats: string[];
  files: Array<{ chat: string; prompt: string; path: string; text: string; title: string }>;
  documents: Array<{ chat: string; title: string; body: string }>;
  pages: Array<{ chat: string; prompt: string; path: string; text: string; title: string }>;
  attachments: Array<{ chat: string; name: string; mime: string; bytes: string | Uint8Array; prompt: string }>;
}

type ToolCall = { name: string; arguments: Record<string, unknown> };

/** Each prompt writes its file and then delivers or publishes it; the stub's plain reply ends the turn. */
export function materialsToolCalls(content: ProjectMaterialsContent) {
  const write = ({ path, text }: { path: string; text: string }): ToolCall =>
    ({ name: "write_file", arguments: { path, content: text, create_parents: true } });
  const steps = new Map<string, ToolCall[]>([
    ...content.files.map((file): [string, ToolCall[]] =>
      [file.prompt, [write(file), { name: "deliver_files", arguments: { files: [{ path: file.path, title: file.title }] } }]]),
    ...content.pages.map((page): [string, ToolCall[]] =>
      [page.prompt, [write(page), { name: "output_publish", arguments: { path: page.path, title: page.title } }]]),
    ...content.attachments.map((attachment): [string, ToolCall[]] => [attachment.prompt, []]),
  ]);
  return (request: StubModelRequest): ToolCall | null => {
    if (!Array.isArray(request.body.tools) || request.body.tools.length === 0) return null;
    const messages = request.messages as Array<{ role?: string; content?: unknown }>;
    for (let index = messages.length - 1; index >= 0; index--) {
      if (messages[index]!.role !== "user") continue;
      const text = JSON.stringify(messages[index]!.content);
      const at = (key: string) => text.lastIndexOf(JSON.stringify(key).slice(1, -1));
      const prompt = [...steps.keys()].filter((key) => at(key) !== -1).sort((a, b) => at(b) - at(a))[0];
      if (!prompt) continue;
      const done = messages.slice(index + 1).filter((message) => message.role === "tool").length;
      return steps.get(prompt)![done] ?? null;
    }
    return null;
  };
}

const post = (body: unknown): RequestInit => ({ method: "POST", body: JSON.stringify(body) });

async function send(server: NativeAppServerHandle, chat: string, text: string, attachments: unknown[] = []) {
  const delivered = async () => {
    const { messages } = await server.api<{ messages: Array<{ role: string; status?: string }> }>(`/messages?chat_id=${encodeURIComponent(chat)}`);
    return messages.filter((message) => message.role === "assistant" && message.status === "delivered").length;
  };
  const before = await delivered();
  await server.api("/messages", post({ chat_id: chat, text, client_message_id: crypto.randomUUID(), attachments }));
  const deadline = Date.now() + 30_000;
  while ((await delivered()) === before) {
    if (Date.now() > deadline) throw new Error(`No reply to ${text}:\n${server.diagnostics()}`);
    await new Promise((done) => setTimeout(done, 100));
  }
}

export async function seedProjectMaterials(server: NativeAppServerHandle, content: ProjectMaterialsContent) {
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ access_mode: "full_access" }) });
  const { project } = await server.api<{ project: { id: string } }>("/projects", post({ source: "scratch", display_name: content.project }));
  const chats: Record<string, string> = {};
  for (const title of content.chats) {
    const { session } = await server.api<{ session: { id: string } }>("/sessions", post({ kind: "project", title, project_id: project.id }));
    chats[title] = session.id;
  }
  for (const item of [...content.files, ...content.pages]) await send(server, chats[item.chat]!, item.prompt);
  for (const { chat, title, body } of content.documents) {
    await server.api("/documents", post({ title, body, author: "butler", chat_id: chats[chat] }));
  }
  for (const attachment of content.attachments) {
    const chat = chats[attachment.chat]!;
    const file = await uploadFixture(server, chat, { name: attachment.name, mimeType: attachment.mime, buffer: Buffer.from(attachment.bytes) });
    await send(server, chat, attachment.prompt, [file]);
  }
  return { projectId: project.id, chats };
}
