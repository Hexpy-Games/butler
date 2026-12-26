/** `word` never truncates; `name` (what it waits for) takes the rest of the line. */
export interface CanonAfterCaption { word: string; name: string }
export interface CanonOrderCopy {
  chain: Record<"user_message" | "schedule" | "detach", string>;
  /** Status words; a waiting step, or one held under a blocked step, shows none (its caption says what it waits for). */
  status: Record<"running" | "failed" | "unfinished" | "done", string>;
  /** What a step waits for, word first. */
  after: (title: string) => CanonAfterCaption;
  afterStack: (title: string, count: number) => CanonAfterCaption;
  heldBy: string; join: string; newStep: string;
  more: (count: number) => string; menu: (title: string) => string;
  startNow: string; unstack: string; remove: string; failed: string; changed: string;
  drag: {
    instructions: string; roleDescription: string; grip: (item: string) => string;
    stack: (front: string, count: number) => string;
    lifted: (item: string, chain: string, step: number) => string;
    newStep: (item: string, chain: string, step: number) => string;
    join: (item: string, chain: string, step: number) => string;
    dropped: (item: string, chain: string, step: number) => string;
    cancelled: (item: string) => string; unchanged: (item: string) => string;
  };
  deck: { expand: (count: number, front: string) => string; fold: (item: string) => string };
}
export interface CanonCopy {
  online: {
    title: string;
    switchLabel: string;
    switchHelp: string;
    signInNeeded: string;
    turnOffTitle: string;
    turnOffConfirm: string;
    turnOff: string;
    linked: string;
    unlinked: string;
    members: string;
    roles: Record<"owner" | "editor" | "viewer", string>;
    roleLabel: string;
    roleOf: (email: string) => string;
    roleMe: (role: string, me: string) => string;
    invited: (role: string) => string;
    email: string;
    invite: string;
    inviteSent: (email: string) => string;
    revokeInvite: string;
    remove: string;
    removeConfirm: (email: string) => string;
    removed: string;
    leave: string;
    leaveConfirm: string;
    left: string;
    detached: string;
    makeLocal: string;
    loadFailed: string;
    status: Record<"connected" | "offline" | "error" | "detached", string>;
    lockedDetached: string;
    lockedViewer: string;
    join: string;
    joinCode: string;
    joinAction: string;
    joinedName: string;
    joined: string;
    joinFailed: string;
    conflictField: (label: string, value: string) => string;
  };
  deletedTask: string;
  deletion: { changeDelete: string; changed: string; addDelete: string; action: string; title: (title: string) => string; detail: string; running: string; deleted: string; missing: string };
  proposalCard: {
    draft: string; changes: string; cancel: string; add: string; apply: string; cancelled: string; superseded: string; stale: string; open: string; name: string;
    currentPlan: string; destinationPlan: string; backlog: string; order: string; project: string; newProject: string; closed: string; opened: string;
    ops: { epicEdit: string; epicMove: string; planCreate: string; planEdit: string; planReorder: string; specEdit: string; specCreate: string };
    receipt: {
      epics: (parts: string) => string; epicCreate: (count: number) => string; epicEdit: (count: number) => string;
      epicMove: (count: number) => string; epicDelete: (count: number) => string; planCreate: string; planEdit: string;
      planReorder: string; specEdit: string; specCreate: string; projectCreate: string;
    };
    target: { newProject: (name: string) => string; plan: (plan: string) => string; backlog: string };
  };
  order: CanonOrderCopy;
  queue: {
    step: (plan: string, epic: string) => string;
    stepEpic: (epic: string) => string;
    removed: string; continued: string; resolved: string; taken: string;
    hold: (epic: string) => string;
    remove: string; proceed: string; openOther: string; take: string;
  };
  criteriaCount: (confirmed: number, total: number) => string;
  criterionState: (id: string, confirmed: boolean) => string;
  criterionActivity: (id: string, confirmed: boolean) => string;
  mcp: {
    trustTitle: (client: string) => string; trustDescription: string; client: string; person: string; requestedPermissions: string;
    trustNotice: (person: string) => string; capabilities: Record<string, string>;
    allow: string; deny: string; revoke: string; remove: string; revoked: string; deleted: string;
    connectedTools: string; noTools: string; capabilityCount: (count: number) => string;
    states: Record<"allowed" | "pending" | "denied" | "revoked", string>;
    working: (person: string, via: string) => string; butler: string;
    createdActivity: string; editedActivity: string; appliedActivity: string; declinedActivity: string;
    activity: string; noActivity: string; more: string; proposal: string; apply: string;
    review: string; newSpec: string; proposer: string; summary: string;
    removedCriteria: string; changedCriteria: string; decline: string;
    before: string; after: string;
    changeKinds: Record<"changed" | "removed" | "added" | "moved", string>;
  };
  inlineEdit: { title: string; description: string; unsaved: string; keep: string; discard: string; saved: string; current: string };
  editor: {
    paragraph: string; heading1: string; heading2: string; heading3: string; bullet: string; number: string;
    check: string; quote: string; code: string; bold: string; link: string; linkAddress: string; linkApply: string; linkRemove: string;
    source: string; rich: string; more: string; blocks: string;
  };
  drafts: {
    saved: (time: string) => string; notSaved: string; keep: string; kept: string; empty: string; count: (n: number) => string;
    untitled: string; found: string; startNew: string; resume: string; remove: string;
  };
  attachFile: string; fileTooLarge: string; tooManyAttachments: string; saving: string; uploadingFile: string;
  searchPlan: string; searchEpic: string; clearSearch: string; noResults: string;
  planGroups: { active: string; finished: string; more: string; less: string };
  overview: string; noPlan: string; personalOrder: string;
  sharedOrder: string; backlogOrderHelp: string; sharedGrip: string; planMissing: string; changePlan: string;
  noEpics: string; noDescription: string; conversationFailed: string; epicPlaceholder: string;
  newInGroup: (group: string) => string; epicCount: (n: number) => string;
  epicCaption: (group: string) => string;
  newEpic: string; newPlan: string; backlog: string;
  epic: string; title: string; description: string; optional: string; plan: string; assignee: string;
  none: string; me: string; cancel: string; create: string; save: string; edit: string; editPlan: string; close: string; dueOn: string;
  titlePlaceholder: string; descriptionPlaceholder: string; titleRequired: string;
  created: string; conflict: string; statusChanged: string; reordered: string; running: string; runningCancel: string;
  openConversation: string; noConversation: string; status: string; specs: string; noSpecs: string; specBody: string; specRevision: (revision: number) => string; progress: string; noTasks: string;
  pendingProposal: string;
  statuses: Record<"planned" | "in_progress" | "in_review" | "blocked" | "done" | "cancelled", string>;
  blockedLane: string; previousLanes: string; nextLanes: string;
  taskStatuses: Record<"draft" | "waiting" | "pending" |
    "running" | "in_review" | "held" | "failed" | "completed" | "blocked" |
    "paused" | "stopped" | "cancelled", string>;
  actionStatuses: Record<"pending" | "active" | "done" | "blocked" | "skipped", string>;
  stages: Record<"conception" | "planning" | "execution" | "review" | "validation" | "reporting", string>;
  done: (done: number, total: number) => string;
  tasks: (done: number, total: number) => string;
  due: (date: string) => string;
  number: string; copyNumber: string;
  moved: (plan: string) => string;
  personLabel: (name: string, self: boolean) => string;
  cardStatusChanged: (title: string, status: string) => string;
  priority: { label: string; settings: string; name: (level: number) => string; namePlaceholder: string; add: string; remove: (level: number) => string; affected: (count: number) => string };
  tags: {
    label: string; add: string; filter: string; search: string; searchPlaceholder: string; empty: string; clearAll: string;
    rename: string; recolor: string; remove: string; name: string; color: string; loading: string;
    colors: Record<"gray" | "red" | "orange" | "yellow" | "green" | "teal" | "blue" | "purple", string>;
    create: (name: string) => string; menu: (name: string) => string; removeTag: (name: string) => string;
    deleteTitle: (name: string) => string; deleteDetail: (n: number) => string;
  };
  git: {
    label: string; link: string; title: string; search: string; searchPlaceholder: string; linked: string; branches: string; commits: string;
    commit: (hash: string) => string; states: Record<"working" | "open" | "draft" | "merged" | "closed" | "missing" | "no_access" | "unknown", string>;
    githubStatus: string; pulls: string; noAccess: string; off: string;
    problems: Record<"not_installed" | "signed_out" | "limited" | "unavailable", string>;
    problemDetails: Record<"not_installed" | "signed_out" | "limited" | "unavailable", string>;
    empty: string; unavailable: string; notFound: string; limit: string; online: string; added: string; removed: string;
  };
  drag: {
    instructions: string; roleDescription: string;
    lifted: (item: string, lane: string, position: number) => string;
    over: (item: string, lane: string, position: number) => string;
    dropped: (item: string, lane: string, position: number) => string;
    cancelled: (item: string) => string; unchanged: (item: string) => string;
  };
}
