/** Exact canon route allowlist; the preload retains ownership of authenticated requests. */
export function canonBridgeInput(url: URL, verb: string, body: () => Record<string, unknown>): { method: string; input: Record<string, unknown> } | null {
  if (url.pathname === "/canon/mcp-grants" && verb === "GET") return { method: "getCanonGrants", input: { state: url.searchParams.get("state") } };
  const grant = url.pathname.match(/^\/canon\/mcp-grants\/([^/]+)\/(allow|deny|revoke)$/u);
  if (grant && verb === "POST") return { method: "decideCanonGrant", input: { id: decodeURIComponent(grant[1]!), action: grant[2] } };
  const criterion = url.pathname.match(/^\/canon\/specs\/([^/]+)\/criteria\/([^/]+)$/u);
  if (criterion && verb === "POST") return { method: "checkCanonCriterion", input: { id: decodeURIComponent(criterion[1]!), criterionId: decodeURIComponent(criterion[2]!), body: body() } };
  const spec = url.pathname.match(/^\/canon\/specs\/([^/]+)$/u);
  if (spec && verb === "GET") return { method: "getCanonSpec", input: { id: decodeURIComponent(spec[1]!) } };
  const activity = url.pathname.match(/^\/canon\/epics\/([^/]+)\/activity$/u);
  if (activity && verb === "GET") return { method: "getCanonActivity", input: { id: decodeURIComponent(activity[1]!), before: url.searchParams.get("before") } };
  const proposal = url.pathname.match(/^\/canon\/proposals\/([^/]+)$/u);
  if (proposal && (verb === "GET" || verb === "POST")) return {
    method: verb === "GET" ? "getCanonProposal" : "resolveCanonProposal", input: { id: decodeURIComponent(proposal[1]!), body: body() },
  };
  const order = url.pathname.match(/^\/sessions\/([^/]+)\/canon\/queue(?:\/(edits|holds|take)(?:\/([^/]+))?)?$/u);
  if (order) {
    const method = verb === "GET" && !order[2] ? "getCanonQueue" : verb === "POST"
      ? order[2] === "edits" && !order[3] ? "editCanonQueue" : order[3] && order[2] === "holds" ? "decideCanonHold" : order[3] && order[2] === "take" ? "takeCanonHere" : undefined : undefined;
    return method ? { method, input: { sessionId: decodeURIComponent(order[1]!), epicId: order[3] ? decodeURIComponent(order[3]) : undefined, body: body() } } : null;
  }
  const project = url.pathname.match(/^\/projects\/([^/]+)\/canon(?:\/(plans|epics|tags|priorities|drafts|backlog\/order|sidebar|sidebar-order|git|git\/candidates))?$/u);
  if (project) {
    const method = verb === "GET" ? (!project[2] ? "getCanon" : project[2] === "sidebar" ? "getCanonSidebar" : project[2] === "tags" ? "getCanonTags" : project[2] === "priorities" ? "getCanonPriorities" : project[2] === "drafts" ? "getCanonDrafts" : project[2] === "git" ? "getCanonGit" : project[2] === "git/candidates" ? "getCanonGitCandidates" : undefined) : verb === "PATCH" ? (project[2] === "priorities" ? "editCanonPriorities" : undefined) : verb === "POST" ?
      ({ tags: "createCanonTag", drafts: "saveCanonDraft", plans: "createCanonPlan", epics: "createCanonEpic", "backlog/order": "orderCanonBacklog", "sidebar-order": "orderCanonSidebar" }[project[2] ?? ""]) : undefined;
    const remote = url.searchParams.get("remote");
    return method ? { method, input: { id: decodeURIComponent(project[1]!), body: body(), ...(remote ? { remote } : {}) } } : null;
  }
  const draft = url.pathname.match(/^\/projects\/([^/]+)\/canon\/drafts\/([^/]+)$/u);
  if (draft && verb === "DELETE") return { method: "deleteCanonDraft", input: { id: decodeURIComponent(draft[1]!), draftId: decodeURIComponent(draft[2]!) } };
  const tag = url.pathname.match(/^\/canon\/tags\/([^/]+)$/u);
  if (tag && (verb === "PATCH" || verb === "DELETE")) {
    return { method: verb === "PATCH" ? "editCanonTag" : "deleteCanonTag", input: { id: decodeURIComponent(tag[1]!), body: body() } };
  }
  const entity = url.pathname.match(/^\/canon\/(plans|epics)\/([^/]+)(\/order|\/conversation|\/progress)?$/u);
  if (entity) {
    const plan = entity[1] === "plans";
    const method = entity[3] === "/progress" ? verb === "GET" && !plan ? "getEpicProgress" : undefined : entity[3] ? verb === "POST" ? (plan && entity[3] === "/order" ? "orderCanonPlan" : !plan && entity[3] === "/conversation" ? "linkCanonConversation" : undefined) : undefined :
      verb === "GET" ? plan ? "getCanonPlan" : "getCanonEpic" : verb === "PATCH" ? plan ? "editCanonPlan" : "editCanonEpic" : verb === "DELETE" && !plan ? "deleteCanonEpic" : undefined;
    if (!method) return null;
    const input = body();
    return { method, input: { id: decodeURIComponent(entity[2]!), ...(method === "linkCanonConversation" ? { sessionId: input.session_id } : { body: input }) } };
  }
  return null;
}
