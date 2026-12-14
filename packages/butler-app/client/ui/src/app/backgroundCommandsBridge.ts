/** Desktop bridge routes; the preload keeps ownership of the authenticated requests. */
export function backgroundCommandsBridgeInput(url: URL, method: string): { method: string; input: Record<string, string> } | null {
  const list = url.pathname.match(/^\/sessions\/([^/]+)\/background-commands$/u);
  if (method === "GET" && list) return { method: "getBackgroundCommands", input: { sessionId: decodeURIComponent(list[1]!) } };
  const action = url.pathname.match(/^\/sessions\/([^/]+)\/background-commands\/([^/]+)\/(stop|view)$/u);
  if (method !== "POST" || !action) return null;
  return { method: action[3] === "stop" ? "stopBackgroundCommand" : "viewBackgroundCommand",
    input: { sessionId: decodeURIComponent(action[1]!), jobId: decodeURIComponent(action[2]!) } };
}
