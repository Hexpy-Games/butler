import { maskActionSecrets } from "./maskActionSecrets.ts";
import { appCopy } from "./copy.ts";
import type { AppCopy } from "./copy.ts";
import { approvalTargetsFromTransport, chatFolderShown, isAbsolutePath } from "./approvalTargets.ts";
import { scheduleTiming } from "./scheduleLabels.ts";
import type { AccessMode, ApprovalSummary, AuthorityApprovalCard, FolderAccess, PermissionRuleOperation } from "./types.ts";

type ApprovalRequestCopy = AppCopy["interfaceTemplates"]["approvalRequest"];

/** The `approval.action_kind` values the agent sends (#277). */
export const APPROVAL_ACTION_KINDS = [
  "generate_image", "edit_image", "edit_files", "run_command", "network_command", "web_request", "use_connector", "manage_schedule",
  "update_project", "start_conversation", "restart_service", "create_worktree", "switch_folder", "manage_conversation", "other",
] as const;
export type ApprovalActionKind = (typeof APPROVAL_ACTION_KINDS)[number];

/** Kinds whose example is the command line, shown as sent. */
const COMMAND_KINDS: ReadonlySet<string> = new Set(["run_command", "network_command"]);

/** A detail line: plain text, or `{ code }` for a command body shown as sent. */
export type ApprovalDetail = string | { code: string };
/** A detail line's characters, however it is drawn. */
export function detailText(line: ApprovalDetail): string {
  return typeof line === "string" ? line : line.code;
}

/** The approval card's content in the app language. */
export interface ApprovalRequestView {
  /** One plain question: what, where and how many. */
  title: string;
  /** Up to three examples, then a "+N more" line; else the targets, else the reason. Never cut. Command bodies are `{ code }`. */
  details: ApprovalDetail[];
  /** Path lines eligible for visual abbreviation; commands remain verbatim. */
  pathDetails?: string[];
  /** What "Always allow in this conversation" covers. */
  conversationScope?: string;
  ruleText?: string;
  /** Picks the icon; `other` for unknown kinds and agents without `approval`. */
  actionKind: ApprovalActionKind;
}

const MAX_EXAMPLES = 3;
/** Target kinds that say what a request without examples acts on. */
const DETAIL_TARGET_KINDS: ReadonlySet<string> = new Set(["connector", "schedule", "other", "outside", "file"]);

const RULE_KEYS = ["read", "write", "command"] as const;

function normalizePermissionRule(rule: unknown): PermissionRuleOperation | undefined {
  if (!isRecord(rule) || (rule.scope !== "conversation" && rule.scope !== "always") || typeof rule.reason !== "string") return undefined;
  if (rule.kind === "folder_access") {
    const access = isRecord(rule.access) ? rule.access : {};
    const entries = Object.entries(access);
    return entries.length && entries.every(([key, value]) => (RULE_KEYS as readonly string[]).includes(key) && (value === "allow" || value === "ask"))
      ? { kind: "folder_access", scope: rule.scope, reason: rule.reason, access: access as FolderAccess } : undefined;
  }
  return (rule.effect === "allow" || rule.effect === "deny") && (rule.kind === "command_prefix" || rule.kind === "folder")
    ? { effect: rule.effect, kind: rule.kind, scope: rule.scope, reason: rule.reason } : undefined;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

/**
 * Narrows a request's transport `approval`. Malformed targets and examples are
 * dropped; a missing kind or an invalid count drops the whole summary, so the
 * card falls back to the legacy text. Target and example paths come out
 * project-relative inside the root and absolute outside; command lines stay as sent.
 */
export function normalizeApprovalSummary(value: unknown): ApprovalSummary | undefined {
  if (!isRecord(value)) return undefined;
  const { action_kind: actionKind, count = 1 } = value;
  if (typeof actionKind !== "string" || !actionKind.trim()) return undefined;
  if (typeof count !== "number" || !Number.isSafeInteger(count) || count < 0) return undefined;
  const { targets, relative } = approvalTargetsFromTransport(value.targets);
  const examples: string[] = [];
  const examplesTruncated: boolean[] = [];
  (Array.isArray(value.examples) ? value.examples : []).forEach((example, index) => {
    if (typeof example !== "string" || !example.trim()) return;
    const text = COMMAND_KINDS.has(actionKind) || !isAbsolutePath(example) ? example : relative(example);
    if (!text) return;
    examples.push(text);
    examplesTruncated.push(Array.isArray(value.examples_truncated) && value.examples_truncated[index] === true);
  });
  const operation = normalizeOperation(value.operation);
  const schedule = normalizeSchedule(value.schedule);
  return {
    actionKind, targets, count, examples,
    ...(operation ? { operation } : {}),
    ...(schedule ? { schedule } : {}),
    ...(value.command_access === "read_only_unisolated" ? { commandAccess: value.command_access } : {}),
    ...(examplesTruncated.some(Boolean) ? { examplesTruncated } : {}),
  };
}

type BrowserStep = NonNullable<NonNullable<ApprovalSummary["operation"]>["browser_steps"]>[number];
function normalizeBrowserSteps(value: unknown): BrowserStep[] | undefined {
  if (!Array.isArray(value)) return undefined;
  return value.flatMap((step): BrowserStep[] => {
    if (!isRecord(step) || typeof step.action !== "string" || typeof step.role !== "string"
      || typeof step.name !== "string" || typeof step.frame !== "string" || !Array.isArray(step.addons)
      || !step.addons.every((addon): addon is string => typeof addon === "string")) return [];
    return [{ action: step.action, role: step.role, name: step.name, frame: step.frame,
      ...(typeof step.value_preview === "string" ? { value_preview: step.value_preview } : {}), addons: step.addons }];
  });
}

function normalizeSchedule(value: unknown): ApprovalSummary["schedule"] {
  if (!isRecord(value) || typeof value.title !== "string"
    || (!["once", "interval", "daily", "weekdays", "update"].includes(String(value.schedule_type)))) return undefined;
  const text = (key: string) => typeof value[key] === "string" && value[key].trim() ? value[key] : undefined;
  const runAt = text("run_at");
  const startAt = text("start_at");
  return { title: value.title.trim(), scheduleType: value.schedule_type as NonNullable<ApprovalSummary["schedule"]>["scheduleType"],
    ...(typeof value.browser_signin === "boolean" ? { browserSignin: value.browser_signin } : value.schedule_type !== "update" ? { browserSignin: false } : {}),
    ...(typeof value.browser_payment === "boolean" ? { browserPayment: value.browser_payment } : value.schedule_type !== "update" ? { browserPayment: false } : {}),
    ...(text("time") ? { time: text("time") } : {}),
    ...(runAt ? { runAt } : {}), ...(startAt ? { startAt } : {}),
    ...(typeof value.interval_seconds === "number" ? { intervalSeconds: value.interval_seconds } : {}),
    ...(isAccessMode(value.access_mode) ? { accessMode: value.access_mode } : {}) };
}

function normalizeOperation(value: unknown): ApprovalSummary["operation"] {
  if (!isRecord(value) || typeof value.tool !== "string" || !value.tool.trim()
    || (value.access !== "read_only" && value.access !== "change")) return undefined;
  const targets = (Array.isArray(value.targets) ? value.targets : [])
    .filter((target): target is string => typeof target === "string" && Boolean(target.trim()));
  const browser_steps = normalizeBrowserSteps(value.browser_steps);
  const rule_prefixes = Array.isArray(value.rule_prefixes)
    ? value.rule_prefixes.filter((prefix): prefix is string => typeof prefix === "string" && !!prefix)
    : [];
  const rule = normalizePermissionRule(value.permission_rule);
  return { tool: value.tool, access: value.access, targets,
    ...(rule_prefixes.length ? { rule_prefixes } : {}),
    ...(Array.isArray(value.read_folders) && value.read_folders.length
      && value.read_folders.every((folder): folder is string => typeof folder === "string")
      ? { read_folders: value.read_folders } : {}),
    ...(Array.isArray(value.write_folders) && value.write_folders.length
      && value.write_folders.every((folder): folder is string => typeof folder === "string")
      ? { write_folders: value.write_folders } : {}),
    ...(Array.isArray(value.command_folders) && value.command_folders.length
      && value.command_folders.every((folder): folder is string => typeof folder === "string")
      ? { command_folders: value.command_folders } : {}),
    ...(rule ? { permission_rule: rule } : {}),
    ...(normalizeImageOperation(value.image) ? { image: normalizeImageOperation(value.image) } : {}),
    ...(typeof value.browser_tab === "string" ? { browser_tab: value.browser_tab } : {}),
    ...(browser_steps ? { browser_steps } : {}),
    ...(typeof value.sign_in_step === "string" ? { sign_in_step: value.sign_in_step } : {}),
    ...(typeof value.wait_reason === "string" ? { wait_reason: value.wait_reason } : {}),
    ...((value.browser_mode === "signed_out" || value.browser_mode === "signed_in") ? { browser_mode: value.browser_mode } : {}),
    ...(value.allow_site === "signed_in" || value.allow_site === "payment" ? { allow_site: value.allow_site } : {}),
    ...(typeof value.allow_conversation === "boolean" ? { allow_conversation: value.allow_conversation } : {}),
    ...(typeof value.command === "string" && value.command.trim() ? { command: value.command } : {}) };
}

/**
 * The card for a pending request: a sentence per action kind; the generic
 * sentence for a kind this App does not know; the legacy `scope` text (then
 * the reason) from an agent that sends no `approval`.
 */
export function approvalRequestView(
  card: Pick<AuthorityApprovalCard, "approval" | "scope" | "reason">,
  copy: ApprovalRequestCopy,
  toolLabels: Record<string, string> = {},
): ApprovalRequestView {
  const { approval, scope } = card;
  if (!approval) {
    return {
      title: scope ? `${scope.title} · ${scope.description}` : card.reason,
      details: [],
      actionKind: "other",
      ...(scope ? { conversationScope: scope.description } : {}),
    };
  }
  const actionKind = knownActionKind(approval);
  const workspace = workspaceLabel(approval, copy);
  const operation = approval.operation;
  if (operation?.tool === "propose_permission_rule" && operation.permission_rule) {
    const rule = operation.permission_rule, p = copy.proposeRule, folder = { code: operation.targets[0] ?? "" };
    const lines = rule.kind === "folder_access"
      ? [folder,
         ...RULE_KEYS.flatMap(key => rule.access[key]
           ? [p.line(p.access[key], rule.access[key] === "ask" ? p.ask : p.effect.allow[rule.scope])] : []),
         ...(Object.values(rule.access).includes("ask") ? [p.askEnds] : [])]
      : [rule.kind === "folder" ? p.folder : p.effect[rule.effect][rule.scope], folder];
    return {
      title: p.title, actionKind: "other",
      details: [...(card.reason === "authority.taintReason" ? [copy.taintReason] : []), ...lines, rule.reason],
    };
  }
  const ruleText = [
    operation?.rule_prefixes?.length ? appCopy.interfaceDetails.rulePrefixes(operation.rule_prefixes.join(", ")) : undefined,
    operation?.read_folders?.length ? appCopy.interfaceDetails.ruleFolders(operation.read_folders.join(", ")) : undefined,
    operation?.write_folders?.length ? appCopy.interfaceDetails.ruleWriteFolders(operation.write_folders.join(", ")) : undefined,
    operation?.command_folders?.length ? appCopy.interfaceDetails.ruleCommandFolders(operation.command_folders.join(", ")) : undefined,
  ].filter(Boolean).join(" · ") || undefined;
  // A tool without a readable label reads as its action kind's sentence, never its internal name.
  const label = operation ? toolLabels[operation.tool] : undefined;
  return {
    title: actionKind === "generate_image" || actionKind === "edit_image" ? sentence(actionKind, approval, workspace, copy) : operation && label && !SENTENCE_KINDS.has(actionKind) ? copy.operation(label, operation.access === "read_only")
      : sentence(actionKind, approval, workspace, copy),
    details: [...(card.reason === "authority.taintReason" ? [copy.taintReason] : []),
      ...(card.reason === "authority.folderAskReason" ? [copy.folderAskReason] : []),
      ...(actionKind === "web_request" ? [copy.webRequestDesc] : []),
      ...actionDetails(approval, actionKind, card, copy)],
    pathDetails: operation ? operationTargets(operation, copy) : [...(!COMMAND_KINDS.has(actionKind) ? approval.examples.filter(isAbsolutePath) : []),
      ...approval.targets.filter(target => target.kind === "outside").map(target => target.path)],
    ruleText,
    conversationScope: ruleText ?? (conversationAction(approval) === "delete" ? copy.covers.deleteConversation
      : approval.targets.some(target => target.kind === "outside") ? copy.covers.other : actionKind === "edit_files" ? copy.covers.editFiles(workspace)
      : COMMAND_KINDS.has(actionKind) ? copy.covers.command(workspace)
        : copy.covers.other),
    actionKind,
  };
}

/** A skipped operation is a statement; its target uses the card's exact detail formatting. */
export function approvalActionView(approval: ApprovalSummary, copy: ApprovalRequestCopy, toolLabels: Record<string, string>) {
  const kind = knownActionKind(approval);
  return {
    label: (approval.operation && toolLabels[approval.operation.tool]) || toolLabels[approval.actionKind] || toolLabels.fallback,
    // The notice is not the decision card. No command appears in it, so it cannot mislead or leak.
    target: COMMAND_KINDS.has(kind) || approval.operation?.command ? "" : maskActionSecrets(detailText(actionDetails(approval, kind, { reason: "" }, copy)[0] ?? "")),
  };
}

function knownActionKind(approval: ApprovalSummary): ApprovalActionKind {
  return (APPROVAL_ACTION_KINDS as readonly string[]).includes(approval.actionKind) ? approval.actionKind as ApprovalActionKind : "other";
}

/** The action's details, separate from permission notices and card explanations. */
function actionDetails(approval: ApprovalSummary, kind: ApprovalActionKind,
  card: Pick<AuthorityApprovalCard, "scope" | "reason">, copy: ApprovalRequestCopy): ApprovalDetail[] {
  const { schedule, operation } = approval;
  if (schedule) return [schedule.title,
    ...(schedule.scheduleType !== "update" ? [scheduleTiming(schedule)]
      : !schedule.accessMode && typeof schedule.browserSignin !== "boolean" && typeof schedule.browserPayment !== "boolean" ? [copy.scheduleUnavailable] : []),
    ...(schedule.accessMode ? [copy.scheduleMode(accessLabel(schedule.accessMode))] : []),
    ...(typeof schedule.browserSignin === "boolean" ? [copy.scheduleSignin(schedule.browserSignin)] : []),
    ...(typeof schedule.browserPayment === "boolean" ? [copy.schedulePayment(schedule.browserPayment)] : []), ...approval.examples].filter(Boolean);
  if (kind === "manage_schedule") return [copy.scheduleUnavailable];
  // Every chat gets its own line, also when two share a title.
  if (kind === "manage_conversation" && operation) return operation.targets;
  // An example is a capped copy of the command: when the operation carries the whole command, a prefix of it is a duplicate.
  const examples = approval.examples.filter(example => !operation?.command || example === operation.command || !operation.command.startsWith(example));
  if (!operation) return details(approval, kind, card, copy);
  // Each text shows once, as its first line (the operation's command before an equal example), as the old Set did.
  const lines = [...operationDetails(operation, copy), ...examples.map(example => COMMAND_KINDS.has(kind) ? { code: example } : example)];
  return lines.filter((line, index) => lines.findIndex(other => detailText(other) === detailText(line)) === index);
}

/** Kinds whose own sentence names the action better than a tool label. */
const SENTENCE_KINDS: ReadonlySet<string> = new Set(["web_request", "manage_schedule", "manage_conversation"]);

/** An operation's targets as shown; a command's target is the folder it runs in. */
function operationTargets(operation: NonNullable<ApprovalSummary["operation"]>, copy: ApprovalRequestCopy): string[] {
  return operation.targets.map(target => chatFolderShown(target, copy.chatFolder)).map(target => operation.command ? copy.commandFolder(target) : target);
}

/** The exact operation, as the local decision shows it. */
function operationDetails(operation: NonNullable<ApprovalSummary["operation"]>, copy: ApprovalRequestCopy): ApprovalDetail[] {
  if (operation.image) {
    const image = operation.image, c = appCopy.conversation.imageTools;
    const quality = c.quality[image.quality as keyof typeof c.quality] ?? image.quality;
    return [`${c.model}: ${image.model}`, `${c.size}: ${image.size === "auto" ? c.default : image.size}`,
      `${c.qualityLabel}: ${image.quality === "auto" ? c.default : quality}`, `${c.prompt}: ${image.prompt}`];
  }
  return [...(operation.command ? [{ code: operation.command }] : []),
    ...(operation.browser_steps ?? []).map(step => [copy.browserStep(step.action, step.role, step.name, step.frame), step.value_preview, ...step.addons].filter(Boolean).join(" · ")),
    ...operationTargets(operation, copy).map((target, index) => index === 0 && operation.browser_mode ? `${target} · ${copy.browserMode[operation.browser_mode]}` : target),
    ...(operation.tool === "browser_sign_in_wait" ? [copy.signInStep(operation.sign_in_step ?? "unknown_form")] : []),
    ...(operation.tool === "browser_pay_wait" ? [copy.payStep(operation.wait_reason ?? "unknown_form")] : [])];
}

function sentence(kind: ApprovalActionKind, approval: ApprovalSummary, workspace: string | null, copy: ApprovalRequestCopy): string {
  const outside = approval.targets.some(target => target.kind === "outside");
  switch (kind) {
    case "generate_image": return appCopy.guided.tools.generate_image;
    case "edit_image": return appCopy.guided.tools.edit_image;
    case "edit_files": return outside ? copy.editFilesOutside(approval.count) : copy.editFiles(approval.count, workspace);
    case "run_command": return outside ? copy.runCommandOutside : copy.runCommand(workspace);
    case "web_request": return copy.webRequest;
    case "network_command": return outside ? copy.networkCommandOutside : copy.networkCommand(workspace);
    case "use_connector": {
      const path = approval.targets.find((target) => target.kind === "connector")?.path.trim() ?? "";
      const slash = path.indexOf("/");
      return slash > 0 ? copy.useConnector(path.slice(slash + 1) || null, path.slice(0, slash))
        : copy.useConnector(path || null, null);
    }
    case "manage_schedule": return copy.manageSchedule[scheduleOperation(approval).operation];
    case "manage_conversation": {
      const action = conversationAction(approval);
      if (action === "delete") return copy.manageConversation.delete(approval.count);
      return action ? copy.manageConversation[action] : copy.generic;
    }
    case "update_project": return copy.updateProject;
    case "start_conversation": return copy.startConversation;
    case "restart_service": return copy.restartService;
    case "create_worktree": return copy.createWorktree;
    case "switch_folder": return copy.switchFolder;
    case "other": return copy.generic;
  }
}

/** The workspace's label: the folder's first, else another target's; `null` reads as "this workspace". */
function workspaceLabel(approval: ApprovalSummary, copy: ApprovalRequestCopy): string | null {
  const label = (approval.targets.find((target) => target.kind === "folder" && target.label?.trim())
    ?? approval.targets.find((target) => target.label?.trim()))?.label?.trim();
  return label ? chatFolderShown(label, copy.chatFolder) : null;
}

/** `automation:create:<id>`, `automation:delete_automation:<id>` or `automation:due:<now>` (the agent's schedule target). */
function scheduleOperation(approval: ApprovalSummary): { operation: "create" | "delete" | "run" | "change" } {
  const path = approval.targets.find((target) => target.kind === "schedule")?.path ?? "";
  const [, operation = ""] = path.split(":");
  if (operation === "create") return { operation: "create" };
  if (operation === "delete" || operation === "delete_automation") return { operation: "delete" };
  if (operation === "due") return { operation: "run" };
  return { operation: "change" };
}

/** `conversation:<action>` (the agent's chat-management target); `undefined` for an action this App does not know. */
function conversationAction(approval: ApprovalSummary): keyof ApprovalRequestCopy["manageConversation"] | undefined {
  const path = approval.targets.find((target) => target.kind === "conversation")?.path ?? "";
  const [, action = ""] = path.split(":");
  switch (action) {
    case "rename": case "archive": case "unarchive": case "stop": case "move": case "move_out": case "delete": return action;
    default: return undefined;
  }
}

function details(
  approval: ApprovalSummary,
  kind: ApprovalActionKind,
  card: Pick<AuthorityApprovalCard, "scope" | "reason">,
  copy: ApprovalRequestCopy,
): ApprovalDetail[] {
  const notice = approval.commandAccess === "read_only_unisolated" ? [copy.readOnlyUnisolated] : [];
  const shown = shownExamples(approval);
  const outside = approval.targets.filter(target => target.kind === "outside").map(target => target.path);
  if (shown.length) {
    const additionalOutside = outside.filter(path => !shown.includes(path));
    const rest = approval.count - shown.length - (kind === "edit_files" ? additionalOutside.length : 0);
    return [...notice, ...additionalOutside, ...shown.map(example => COMMAND_KINDS.has(kind) ? { code: example } : example),
      ...(rest > 0 ? [copy.more(rest)] : [])];
  }
  // Without examples, say what the request acts on: its targets, else the reason.
  const targets = approval.targets.filter((target) => DETAIL_TARGET_KINDS.has(target.kind)).map((target) => target.path);
  const lines = targets.map((line) => line.trim()).filter(Boolean);
  if (lines.length || kind !== "other") return lines;
  const fallback = (card.scope?.description ?? card.reason).trim();
  return fallback ? [fallback] : [];
}

/** Up to three examples as the card shows them: a capped one ends in `…`. */
function shownExamples(approval: ApprovalSummary): string[] {
  return approval.examples.slice(0, MAX_EXAMPLES).map((example, index) => approval.examplesTruncated?.[index] ? `${example}…` : example);
}

/** A step only the user can do in a tab (a sign-in step, a secure field, ...):
 * a hand-off, not a permission. The tab id never reaches the card. */
export interface BrowserHandoffView { title: string; details: string[]; signIn: boolean }

export function browserHandoffView(
  card: Pick<AuthorityApprovalCard, "approval">,
  copy: ApprovalRequestCopy,
  canOpenTab: boolean,
): BrowserHandoffView | undefined {
  const operation = card.approval?.operation;
  const where = canOpenTab ? copy.signInHandoff.inTab : copy.signInHandoff.onDesktop;
  const site = operation?.targets.find(Boolean);
  if (operation?.tool === "browser_sign_in_wait") {
    const step = copy.signInStep(operation.sign_in_step ?? "unknown_form");
    return { title: copy.signInHandoff.title, details: [site ? `${site} · ${step}` : step, where], signIn: true };
  }
  if (operation?.tool === "browser_pay_wait") {
    const step = copy.payStep(operation.wait_reason ?? "unknown_form");
    return { title: copy.payHandoff, details: [site ? `${site} · ${step}` : step, where], signIn: true };
  }
  if (operation?.tool !== "browser_wait_for_user") return undefined;
  const reason = operation.wait_reason ?? "other";
  return { title: copy.waitHandoff(reason), details: site ? [site, where] : [where], signIn: ["sign_in", "secure_field", "secure_keypad"].includes(reason) };
}

function isAccessMode(value: unknown): value is AccessMode {
  return typeof value === "string" && ["auto", "read_only", "ask_first", "ask_except_reads", "full_access"].includes(value);
}
function accessLabel(mode: AccessMode): string {
  const p = appCopy.permissions;
  return { auto: p.auto, read_only: p.readOnly, ask_first: p.askAlways, ask_except_reads: p.askFirst, full_access: p.fullAccess }[mode];
}

function normalizeImageOperation(value: unknown): import("./types").ImageApprovalOperation | undefined {
  if (!isRecord(value) || !["action", "model", "model_ref", "size", "quality", "prompt"].every(key => typeof value[key] === "string")
    || !Array.isArray(value.images) || !value.images.every(id => typeof id === "string")) return;
  return { action: value.action as string, model: value.model as string, model_ref: value.model_ref as string,
    size: value.size as string, quality: value.quality as string, prompt: value.prompt as string, images: value.images as string[],
    ...(typeof value.mask === "string" ? { mask: value.mask } : {}) };
}
