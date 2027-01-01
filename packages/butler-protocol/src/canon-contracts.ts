export type { CanonQueueView, CanonQueueItem, CanonQueueEdit, CanonQueueChanged, CanonQueueConflict, CanonHoldDecision, CanonHoldPanel, CanonTakeHerePanel, CanonStepOrigin } from "./canon-queue-contracts";

/** Canon gateway wire contracts. Entity revisions are numeric CAS tokens. */
export type CanonStatus = "planned" | "in_progress" | "in_review" | "blocked" | "done" | "cancelled";
export type WorkTaskStatus = "draft" | "waiting" | "pending" | "running" | "in_review" | "held" | "failed" | "completed" | "blocked" | "paused" | "stopped" | "cancelled";
export type TaskCounts = { total: number } & Partial<Record<WorkTaskStatus, number>>;
export type CanonTagColor = "gray" | "red" | "orange" | "yellow" | "green" | "teal" | "blue" | "purple";
export interface EpicTag { id: string; name: string; color: CanonTagColor }
export interface CanonTag extends EpicTag {
  project_id: string;
  name_key: string;
  revision: number;
  created_at: number;
  updated_at: number;
  created_by: string;
}
export interface CanonTagCreateInput { name: string; color: CanonTagColor }
export interface CanonTagEditInput { expected_revision: number; name?: string; color?: CanonTagColor }
export interface CanonTagExists extends Error { code: "tag_exists"; status: 409; existing: CanonTag }
export interface CanonPriorityLevel { level: number; name: string }
export interface CanonPriorities { project_id: string; levels: CanonPriorityLevel[]; revision: number }
export interface CanonPrioritiesInput { expected_revision: number; levels: CanonPriorityLevel[] }
export interface CanonAgent { person: string; via: string }
export interface CanonActor { person?: string | null; via?: string | null; origin?: string; client?: string; account?: string; device?: string }
export interface CanonActivity { seq: number; entity_id: string; kind: string; from?: CanonStatus; to?: CanonStatus; summary: string; body: string | null; actor: CanonActor; at: number }
export interface CanonActivityPage { activity: CanonActivity[]; activity_before: number | null }
export interface CanonMcpProposal { id: string; spec_id: string | null; summary: string; current_body: string | null; proposed_body: string; actor: CanonActor; base_revision: number | null; created_at: string; approval: { removed: string[]; changed: string[] } | null }
export interface CriteriaCount { confirmed: number; total: number }
export type CanonGitKind = "branch" | "commit" | "pr";
export interface CanonGitRef { kind: CanonGitKind; repo: string; ref: string }
export type CanonGitLinkState = "working" | "open" | "draft" | "merged" | "closed" | "missing" | "no_access" | "unknown";
export interface CanonGitPull { number: number; repo: string; base: string | null }
/** `state` is null for a PR that has not been answered yet and is about to be asked. */
export interface CanonGitLink extends CanonGitRef { epic_id: string; title: string | null; state: CanonGitLinkState | null; pull: CanonGitPull | null }
export type CanonGitProblem = "not_installed" | "signed_out" | "limited" | "unavailable";
export interface CanonGitHosting { enabled: boolean; ask: boolean; problem: CanonGitProblem | null }
export interface CanonGitLinks { links: CanonGitLink[]; hosting: CanonGitHosting }
export interface CanonGitPulls { pulls: Array<{ repo: string; ref: string; title: string }>; problem: CanonGitProblem | null }
export interface CanonGitCandidates { branches: string[]; commits: Array<{ ref: string; title: string | null }> }
export interface CanonWork {
  /** Task number in its project; absent while an online project's server does not give one. */
  number?: number | null;
  /** Level 0 (P0) to 9; absent while an online project's server does not give one. */
  priority?: number | null;
  criteria?: CriteriaCount | null;
  agent?: CanonAgent | null;
  tags: EpicTag[];
  /** Linked Git branches, commits and PRs; absent without links or for an online project. */
  git?: CanonGitRef[];
  id: string;
  project_id: string;
  plan_id: string | null;
  home_session_id: string | null;
  session_ids: string[];
  sessions: Array<{ session_id: string; bound_at: number; origin: "user" | "butler"; worked: 0 | 1 }>;
  title: string;
  description: string;
  kind: string | null;
  canon_status: CanonStatus;
  canon_status_source: "runtime" | "person" | null;
  assignee: string | null;
  plan_rank: string | null;
  origin: "chat" | "dialog" | "board" | "mcp";
  revision: number;
  /** Last edit, in milliseconds. */
  updated_at?: number;
}
export interface EpicCard extends CanonWork {
  task_counts: TaskCounts;
  pending_spec_proposals?: number;
  running?: boolean;
  delete_blocked?: boolean;
  /** Its place in its home conversation's queue; `hold` marks a step waiting on a decision. */
  queue?: { state: "waiting" | "running" | "held" | "done"; hold: boolean; finished_at: number | null } | null;
}
export interface CanonPlan {
  updated_at?: number;
  id: string;
  project_id: string;
  title: string;
  description: string;
  due_on: string | null;
  status: "open" | "closed";
  revision: number;
}
export interface PlanCards extends CanonPlan { works: EpicCard[] }
export interface CanonOverview {
  project_id: string;
  backlog_revision: number;
  backlog: EpicCard[];
  plans: PlanCards[];
}
export interface PlanDetail extends PlanCards { progress: { total: number; done: number } }
export interface SpecCriterion {
  confirmed: boolean;
  node_id: string;
  revision: number;
  criterion_id: string;
  part_id: string;
  text: string;
}
export interface SpecNode {
  revision: number;
  latest_revision?: number | null;
  node_id: string;
  parent_node_id: string | null;
  concern_id: string;
  active_revision: number | null;
  lifecycle: "draft" | "active" | "retired";
  active: { node_id: string; revision: number; body_hash: string; parser_version: string; state: string } | null;
  criteria: SpecCriterion[];
  children: SpecNode[];
}
/** GET /canon/specs/{node_id}: the published body; null until the node has a publication. */
export interface CanonSpecDetail { id: string; title: string; revision: number; body: string | null; criteria: unknown[] }
export interface WorkTask {
  id: string;
  work_id: string;
  title: string;
  description: string;
  status: WorkTaskStatus;
  assignee_session_id: string | null;
  blocked_reason: string | null;
  chain_id: string | null;
  step_index: number | null;
  stack_position: number | null;
  hold_reason: "predecessor_failed" | "predecessor_stopped" | null;
  failure_reason: string | null;
  revision: number;
}
export interface CanonAttachment {
  file_id: string; kind: "image" | "text" | "generic"; mime_type: string; safe_name: string;
  size_bytes: number; sha256: string; url: string; signed_url?: string; created_at: string;
  width?: number | null; height?: number | null;
}
export interface EpicDraftBody { title: string; description: string; plan_id: string | null; assignee: string | null; tags: string[] }
/** Text started for a new task, private to this Butler. */
export interface EpicDraft { id: string; revision: number; kept: boolean; updated_at: string; body: EpicDraftBody; attachments: CanonAttachment[] }
export interface EpicDraftInput { id?: string; revision?: number; kept: boolean; body: EpicDraftBody }
export interface EpicDetail extends EpicCard { activity?: CanonActivity[]; activity_before?: number | null; proposals?: CanonMcpProposal[]; attachments?: CanonAttachment[]; specs: SpecNode[]; tasks: WorkTask[] }
export interface EpicProgressSnapshot {
  epic_id: string;
  running: boolean;
  stage: "conception" | "planning" | "execution" | "review" | "validation" | "reporting" | null;
  stage_history: Array<{ work_id: string; revision: number; stage: NonNullable<EpicProgressSnapshot["stage"]>; summary: string; created_at: string }>;
  actions: Array<{ work_id: string; actionKey: string; description: string; dependencyKeys: string[]; status: "pending" | "active" | "done" | "blocked" | "skipped"; note?: string }>;
  disposition: "open" | "blocked" | "completed" | null;
  counts: { completed: number; total: number };
}
export interface PlanInput {
  expected_revision?: number;
  title?: string;
  description?: string;
  due_on?: string | null;
  status?: "open" | "closed";
}
export interface EpicInput {
  expected_revision?: number;
  title?: string;
  description?: string;
  status?: CanonStatus;
  assignee?: string | null;
  plan_id?: string | null;
  before_id?: string;
  tags?: string[];
  priority?: number | null;
  /** Each replaces all links of its kind, at most 20; a commit may be an abbreviated hash. */
  branches?: string[];
  commits?: string[];
  /** Replaces all linked PRs, at most 20: a github.com PR address, `#n` of origin, or `github.com/owner/name#n`. */
  prs?: string[];
}
export interface CanonOrderInput { work_ids: string[]; expected_revision: number }
export interface CanonProgressChanged { project_id: string; epic_id: string }
export interface CanonChanged {
  project_id: string;
  kind: "plan" | "backlog" | "work" | "spec_node" | "tag" | "priority" | "all";
  id: string;
  revision: number;
  origin: "local" | "remote" | "mcp" | "butler";
  event_seq: number;
  online?: true;
  ended?: true;
}
export interface CanonConflict extends Error {
  code: "conflict";
  status: 409;
  current: { revision: number };
}
export interface CanonSidebarGroup {
  key: string;
  kind: "backlog" | "plan";
  title: string;
  plan_revision?: number;
  rows: EpicCard[];
}
export interface CanonSidebar { project_id: string; groups: CanonSidebarGroup[] }
export interface CanonSidebarOrderInput { group_key: string; work_ids: string[] }
export interface CanonConversation { session_id: string; work: EpicDetail }

export interface CanonConversationInput { sessionId?: string }

/** Ordered selection for an atomic queue move; supply exactly one form. */
export type CanonQueueMoveSelection =
  | { epic_id: string; epic_ids?: never }
  | { epic_ids: string[]; epic_id?: never };

export type CanonSpaceRole = "owner" | "editor" | "viewer";
export interface CanonSpace { id: string; name: string; owner_account_id: string; role: CanonSpaceRole; created_at: string; project_id: string | null }
export interface CanonOnlineLink { project_id: string; space_id: string; role: CanonSpaceRole; state: "linked" | "detached"; connection: "connected" | "offline" | "error" }
export interface CanonOnlineStatus { links: CanonOnlineLink[] }
export interface CanonSpaceMember { account_id: string; email: string; role: CanonSpaceRole; added_at: string }
export interface CanonSpaceInvite { id: string; email: string; role: "editor" | "viewer"; expires_at: string }
export interface CanonSpaceMembers { members: CanonSpaceMember[]; invites: CanonSpaceInvite[] }
export type CanonOnlineAction =
  | { action: "spaces" }
  | { action: "link"; project_id: string; name: string }
  | { action: "join"; project_id: string; token: string }
  | { action: "members"; project_id: string }
  | { action: "invite"; project_id: string; email: string; role: "editor" | "viewer" }
  | { action: "revoke_invite"; project_id: string; invite_id: string }
  | { action: "set_role"; project_id: string; account_id: string; role: "editor" | "viewer" }
  | { action: "remove_member"; project_id: string; account_id: string }
  | { action: "leave"; project_id: string }
  | { action: "unlink"; project_id: string };
export interface CanonConflictBody { conflict: true; fields: Record<string, unknown> }
