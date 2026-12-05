// Round 17: everything the three simulations say. 일상 업무 and 브라우저 are from an
// ordinary week (a shop needs an order number for an exchange; a lamp's price at other shops); 프로젝트 is
// development work (a login failure, through to the hotfix). All names, shops, hosts and addresses are invented.

export const TABS = ["Everyday work", "Browser", "Projects"] as const;

export const APP = {
  placeholder: "Ask Butler anything",
  // The app's access modes: 먼저 확인 asks before changes and commands; 알아서 진행 asks only for risky work.
  access: { ask: "Ask first", auto: "Auto" },
  model: "Qwen3.8",
  effort: "Medium",
  working: "Working",
  // The live row before an answer's first text (the app: 요청을 접수했습니다. / 생각 중입니다. / 응답을 작성하고 있습니다.).
  thinking: "Thinking.",
  copy: "Copy message",
  copied: "Copied",
  // The app's activity record, in its own words. In a topic conversation a turn that used tools keeps a collapsed
  // header above its answer ("활동 · 완료 · N개 기록"); while it runs the header reads "현재 · …" over the current
  // step, with a status line under it. The general 대화 keeps no record: only a live status line naming the tool.
  activityLive: "Current · Working · 1 record",
  activityDone: "Activity · Done · 1 record",
  approvalWaiting: "Waiting for your approval.",
  answerDone: "Reply completed",
  workedFor: (duration: string) => `Worked for ${duration}`,
  // The app's own actions under a 버틀러 message in the general 대화.
  branchChat: "Start a new conversation",
  branchProject: "Start a new project",
  // The title row's buttons, by the app's own labels (ko.ts showLeftPanel, moreActions; session-info.ts, file-viewer.ts title).
  chrome: { showSidebar: "Show sidebar", more: "More actions", sessionInfo: "Session info", fileViewer: "View files", browser: "Browser" },
} as const;

export const MAIL = {
  title: "Conversation",
  time: "9:14 AM",
  // 버틀러, first, in one message: what came, what it needs, and how it proposes to answer; then the mail, then the
  // draft. It decides nothing for the user: the shop asks for a fact the user already has (an order number).
  lead: "Moaknit wrote back. They need your order number for the exchange, so I found it in the order confirmation email and drafted a reply.",
  from: "Moaknit · Re: Cardigan size exchange",
  mail: [
    "Hello, this is Moaknit :)",
    "We can exchange the cardigan size you asked about. But we couldn't find an order under the name you left, sorry!",
    "Send us your order number and we'll set it up right away!",
  ],
  draft: "Reply draft",
  reply: [
    "Hello, and thank you for the reply.",
    "My order number is 2611030582. Please go ahead with the exchange.",
  ],
  sign: "Seoyun Kim",
  // One cycle: read the draft, say "send it", allow the send (the app asks before every connector call that sends), done.
  ask: "Send it as is",
  askTime: "9:15 AM",
  sentTime: "9:15 AM",
  // 대화's live status while the connector tool runs: the tool's label and the turn's timer, as the app words them.
  toolRunning: "Running tool · 0m 3s",
  consent: { eyebrow: "Permission", title: "Use the send tool from mail?", risk: "Medium risk", deny: "Deny", allow: "Allow once", scope: "Choose permission scope", inChat: "Always allow in this conversation" },
  // Done, and the one useful thing next (버틀러 already speaks first when mail arrives).
  sent: "Sent. I'll let you know when Moaknit confirms the exchange.",
} as const;

export const BROWSER = {
  title: "Lamp price comparison",
  browser: "Browser",
  /** The titlebar toggle while the pane is open (browser.hide). */
  hidePane: "Hide browser",
  // The page the user was looking at, and the pages 버틀러 visits. Invented shops on example hosts; one product, three prices.
  product: "Moru Mushroom Lamp Amber",
  mine: { tab: "Moru Mushroom Lamp : Dalbam Store", host: "dalbam.example", path: "/lamp/moru-amber", shop: "Dalbam Store", price: "₩89,000", note: "Free shipping" },
  other: { tab: "Moru Mushroom Lamp : Morak Shop", host: "morak.example", path: "/goods/moru-lamp-amber", shop: "Morak Shop", price: "₩84,000", note: "Shipping ₩3,000" },
  search: { tab: "Moru Mushroom Lamp : Pogeun Market", host: "pogeun.example", path: "/search?q=moru+mushroom+lamp", shop: "Pogeun Market", query: "Moru Mushroom Lamp", count: "6 items · Lowest price" },
  found: { tab: "Moru Mushroom Lamp Amber : Pogeun Market", host: "pogeun.example", path: "/item/moru-lamp-amber", shop: "Pogeun Market", price: "₩79,000", note: "Free shipping" },
  results: [["Moru Mushroom Lamp Amber", "₩79,000"], ["Moru Mushroom Lamp Cream", "₩79,000"], ["Moru Mini Lamp", "₩52,000"], ["Wood Mushroom Stand", "₩72,000"]],
  pickMode: "Picking",
  pickHint: "Drag into the chat",
  pickKeys: "↑↓ adjust range · ⌥ drag for an area",
  finish: "Done",
  hoverTag: "div.photo · 208 × 208",
  ask: "How much is this elsewhere?",
  // The turn's activity: one record; its current step lists the browser tools used so far (the app's tool labels).
  step: { title: "Working", meta: "Working · 08:41:12 PM" },
  tools: { open: "Open tab", read: "Read page", act: "Browser action" },
  worked: "16s", time: "8:41 PM",
  agent: "Butler is browsing",
  takeOver: "Take over",
  stop: "Stop task",
  butler: "Butler",
  looking: "Looking",
  answer: "With shipping included, Pogeun Market is the cheapest.",
  table: { head: ["Store", "With shipping"], rows: [["Pogeun Market", "₩79,000"], ["Morak Shop", "₩87,000"], ["Dalbam Store", "₩89,000"]] },
  labels: { back: "Back", forward: "Forward", reload: "Reload", pick: "Pick elements", scrap: "Scrap", bookmarks: "Bookmarks", more: "More", remove: "Delete" },
} as const;

export const PROJECT = {
  chatTitle: "Login failure hotfix",
  boardTitle: "Project dashboard",
  ask: "Social login is failing on iOS. Split it into epics, through to shipping the hotfix",
  lead: "I split it into three epics, through to shipping the hotfix. Review and add them.",
  step: { title: "Working", meta: "Working · 10:02:47 AM", tool: "Working" },
  worked: "2s", time: "10:02 AM",
  draft: "Epic draft · Butler",
  target: "Add Epics to '2.4.1 hotfix'",
  drafts: [
    ["Reproduce the OAuth callback failure", "Reproduce the path where the login callback ends in a 401 on iOS Safari, and capture the logs."],
    ["Fix the cause and add a regression test", "Fix the cause found in the reproduction, and add a regression test for the same path."],
    ["Verify on staging, then ship 2.4.1", "Check the login success rate on staging, then ship the hotfix."],
  ],
  projectLabel: "Project",
  project: "Mobile app",
  cancel: "Cancel",
  add: "Add",
  receipt: "3 Epics added",
  open: "Open",
  planned: "Planned",
  plan: "2.4.1 hotfix",
  // The board once the three are registered, drawn as the app's project dashboard draws it (origin/main 82cd9a7f86:
  // ProjectDashboardView + CanonBoard + EpicCard): title, description, the five tabs, the plan and tag filters, the
  // plan's lanes, and on each card its assignee, tags, place in the plan and work count. Round 35 (owner 2026-12-05).
  description: "The iOS and Android apps, through to release, in one place.",
  tabs: ["Overview", "Board", "Materials", "History", "Statistics"],
  newChat: "New chat", newPlan: "New Plan", tagFilter: "Tags", composer: "Talk about this Epic",
  planNotes: ["1/7 done · by Nov 14", "2/7 done · by Nov 14"],
  lanes: ["Planned", "Running", "In review", "Blocked", "Done"],
  picked: { title: "Reproduce the OAuth callback failure", notes: ["#5", "#5 · Work 0/3", "#5 · Work 3/3"], who: "Seoyeon", self: true, tags: [["iOS", "blue"], ["Login", "purple"]] },
  waiting: [
    { title: "Fix the cause and add a regression test", note: "#6", who: "Seoyeon", self: true, tags: [["Login", "purple"], ["Test", "green"]] },
    { title: "Verify on staging, then ship 2.4.1", note: "#7", who: "Minjun", tags: [["Release", "orange"]] },
  ],
  doing: [{ title: "Collect login error logs", note: "#3 · Work 2/3", who: "Jia", tags: [["Login", "purple"], ["Observability", "teal"]] }],
  review: [{ title: "Refresh token retry logic", note: "#2 · Work 4/4", who: "Minjun", tags: [["iOS", "blue"], ["Login", "purple"]] }],
  blocked: [{ title: "Renew the Apple sign-in certificate", note: "#4", who: "Jia", tags: [["iOS", "blue"], ["Infra", "gray"]] }],
  done: [{ title: "Login failure rate dashboard", note: "#1 · Work 3/3", who: "Seoyeon", self: true, tags: [["Observability", "teal"]] }],
  newEpic: "New Epic",
} as const;

/** The tab strip's words as the app's BrowserArea passes them (browser.title, agentControl, newTab, loading, crashed);
 *  the rest of the DS demo map already matches the app. */
export const TAB_LABELS = { tabs: "Browser", working: "Butler is browsing", untitled: "New tab", loading: "Loading", crashed: "Tab crashed" };
