// Round 17: everything the three simulations say. 일상 업무 and 브라우저 are from an
// ordinary week (a shop needs an order number for an exchange; a lamp's price at other shops); 프로젝트 is
// development work (a login failure, through to the hotfix). All names, shops, hosts and addresses are invented.
import { TAB_STRIP_LABELS_KO } from "@/butler-ds/blocks/TabStrip/TabStrip.demo";

export const TABS = ["일상 업무", "브라우저", "프로젝트"] as const;

export const APP = {
  placeholder: "버틀러에게 무엇이든 물어보세요",
  // The app's access modes: 먼저 확인 asks before changes and commands; 알아서 진행 asks only for risky work.
  access: { ask: "먼저 확인", auto: "알아서 진행" },
  model: "Qwen3.8",
  effort: "보통",
  working: "작업 중",
  // The live row before an answer's first text (the app: 요청을 접수했습니다. / 생각 중입니다. / 응답을 작성하고 있습니다.).
  thinking: "생각 중입니다.",
  copy: "메시지 복사",
  copied: "복사됨",
  // The app's activity record, in its own words. In a topic conversation a turn that used tools keeps a collapsed
  // header above its answer ("활동 · 완료 · N개 기록"); while it runs the header reads "현재 · …" over the current
  // step, with a status line under it. The general 대화 keeps no record: only a live status line naming the tool.
  activityLive: "현재 · 작업 중 · 1개 기록",
  activityDone: "활동 · 완료 · 1개 기록",
  approvalWaiting: "허용 여부를 기다리고 있습니다.",
  answerDone: "답변 완료",
  workedFor: (duration: string) => `${duration} 동안 작업`,
  // The app's own actions under a 버틀러 message in the general 대화.
  branchChat: "새 주제대화 시작",
  branchProject: "새 프로젝트 시작",
  // The title row's buttons, by the app's own labels (ko.ts showLeftPanel, moreActions; session-info.ts, file-viewer.ts title).
  chrome: { showSidebar: "사이드바 보기", more: "더보기", sessionInfo: "세션 정보", fileViewer: "파일 보기", browser: "브라우저" },
} as const;

export const MAIL = {
  title: "대화",
  time: "오전 9:14",
  // 버틀러, first, in one message: what came, what it needs, and how it proposes to answer; then the mail, then the
  // draft. It decides nothing for the user: the shop asks for a fact the user already has (an order number).
  lead: "모아니트에서 답장이 왔습니다. 교환하려면 주문번호가 필요하다고 해서, 주문 확인 메일에서 찾아 답장을 써 두었습니다.",
  from: "모아니트 · Re: 카디건 사이즈 교환 문의",
  mail: [
    "안녕하세요 고객님, 모아니트입니다 :)",
    "문의 주신 카디건 사이즈 교환 가능합니다. 그런데 남겨 주신 성함으로는 주문 조회가 안 돼서요ㅠㅠ",
    "주문번호 알려 주시면 바로 접수해 드릴게요!",
  ],
  draft: "답장 초안",
  reply: [
    "안녕하세요. 답변 감사합니다.",
    "주문번호는 2611030582입니다. 교환 접수 부탁드려요.",
  ],
  sign: "김서윤 드림",
  // One cycle: read the draft, say "send it", allow the send (the app asks before every connector call that sends), done.
  ask: "그대로 보내줘",
  askTime: "오전 9:15",
  sentTime: "오전 9:15",
  // 대화's live status while the connector tool runs: the tool's label and the turn's timer, as the app words them.
  toolRunning: "도구 실행 중 · 0분 3초",
  consent: { eyebrow: "권한", title: "mail의 send 도구를 사용할까요?", risk: "위험 보통", deny: "거절", allow: "이번만 허용", scope: "허용 범위 선택", inChat: "이 대화에서 계속 허용" },
  // Done, and the one useful thing next (버틀러 already speaks first when mail arrives).
  sent: "보냈습니다. 모아니트에서 접수 확인이 오면 알려 드리겠습니다.",
} as const;

export const BROWSER = {
  title: "조명 가격 비교",
  browser: "브라우저",
  /** The titlebar toggle while the pane is open (browser.hide). */
  hidePane: "브라우저 닫기",
  // The page the user was looking at, and the pages 버틀러 visits. Invented shops on example hosts; one product, three prices.
  product: "모루 버섯 램프 앰버",
  mine: { tab: "모루 버섯 램프 : 달밤상회", host: "dalbam.example", path: "/lamp/moru-amber", shop: "달밤상회", price: "89,000원", note: "무료 배송" },
  other: { tab: "모루 버섯 램프 : 모락상점", host: "morak.example", path: "/goods/moru-lamp-amber", shop: "모락상점", price: "84,000원", note: "배송비 3,000원" },
  search: { tab: "모루 버섯 램프 : 포근마켓", host: "pogeun.example", path: "/search?q=모루+버섯+램프", shop: "포근마켓", query: "모루 버섯 램프", count: "상품 6개 · 낮은 가격순" },
  found: { tab: "모루 버섯 램프 앰버 : 포근마켓", host: "pogeun.example", path: "/item/moru-lamp-amber", shop: "포근마켓", price: "79,000원", note: "무료 배송" },
  results: [["모루 버섯 램프 앰버", "79,000원"], ["모루 버섯 램프 크림", "79,000원"], ["모루 미니 램프", "52,000원"], ["우드 버섯 스탠드", "72,000원"]],
  pickMode: "요소 선택 중",
  pickHint: "끌어서 대화에 놓기",
  pickKeys: "↑↓ 범위 조절 · ⌥ 드래그로 영역",
  finish: "끝내기",
  hoverTag: "div.photo · 208 × 208",
  ask: "이거 다른 데는 얼마야?",
  // The turn's activity: one record; its current step lists the browser tools used so far (the app's tool labels).
  step: { title: "작업 중", meta: "작업 중 · 오후 08:41:12" },
  tools: { open: "탭 열기", read: "페이지 읽기", act: "브라우저 조작" },
  worked: "16초", time: "오후 8:41",
  agent: "버틀러가 조작 중",
  takeOver: "직접 조작",
  stop: "작업 중지",
  butler: "버틀러",
  looking: "보는 중",
  answer: "배송비까지 넣으면 포근마켓이 가장 쌉니다.",
  table: { head: ["가게", "배송비 포함"], rows: [["포근마켓", "79,000원"], ["모락상점", "87,000원"], ["달밤상회", "89,000원"]] },
  labels: { back: "뒤로", forward: "앞으로", reload: "새로고침", pick: "요소 선택", scrap: "스크랩", bookmarks: "북마크", more: "더 보기", remove: "삭제" },
} as const;

export const PROJECT = {
  chatTitle: "로그인 실패 핫픽스",
  boardTitle: "프로젝트 대시보드",
  ask: "iOS에서 소셜 로그인이 실패해. 핫픽스 배포까지 과제로 나눠 줘",
  lead: "핫픽스 배포까지 과제 세 개로 나눴습니다. 확인하고 등록해 주세요.",
  step: { title: "작업 중", meta: "작업 중 · 오전 10:02:47", tool: "작업 중" },
  worked: "2초", time: "오전 10:02",
  draft: "과제 초안 · 버틀러",
  target: "‘2.4.1 핫픽스’에 과제 등록",
  drafts: [
    ["OAuth 콜백 실패 재현", "iOS Safari에서 로그인 콜백이 401로 끝나는 경로를 재현하고 로그를 남깁니다."],
    ["원인 수정과 회귀 테스트", "재현에서 확인한 원인을 고치고, 같은 경로의 회귀 테스트를 추가합니다."],
    ["staging 검증 후 2.4.1 배포", "staging에서 로그인 성공률을 확인한 뒤 핫픽스를 배포합니다."],
  ],
  projectLabel: "프로젝트",
  project: "모바일 앱",
  cancel: "취소",
  add: "등록",
  receipt: "과제 3개 등록",
  open: "열기",
  planned: "예정",
  plan: "2.4.1 핫픽스",
  // The board once the three are registered, drawn as the app's project dashboard draws it (origin/main 82cd9a7f86:
  // ProjectDashboardView + CanonBoard + EpicCard): title, description, the five tabs, the plan and tag filters, the
  // plan's lanes, and on each card its assignee, tags, place in the plan and work count. Round 35 (owner 2026-12-05).
  description: "iOS와 Android 앱, 배포까지 한곳에서 진행합니다.",
  tabs: ["개요", "보드", "자료", "기록", "통계"],
  newChat: "새 대화", newPlan: "새 계획", tagFilter: "태그", composer: "이 과제에 대해 말해 보세요",
  planNotes: ["1/7 완료 · 11월 14일까지", "2/7 완료 · 11월 14일까지"],
  lanes: ["예정", "진행 중", "검토 중", "막힘", "완료"],
  picked: { title: "OAuth 콜백 실패 재현", notes: ["5번째", "5번째 · 작업 0/3", "5번째 · 작업 3/3"], who: "서연", self: true, tags: [["iOS", "blue"], ["로그인", "purple"]] },
  waiting: [
    { title: "원인 수정과 회귀 테스트", note: "6번째", who: "서연", self: true, tags: [["로그인", "purple"], ["테스트", "green"]] },
    { title: "staging 검증 후 2.4.1 배포", note: "7번째", who: "민준", tags: [["배포", "orange"]] },
  ],
  doing: [{ title: "로그인 에러 로그 수집", note: "3번째 · 작업 2/3", who: "지아", tags: [["로그인", "purple"], ["관측", "teal"]] }],
  review: [{ title: "refresh token 재시도 로직", note: "2번째 · 작업 4/4", who: "민준", tags: [["iOS", "blue"], ["로그인", "purple"]] }],
  blocked: [{ title: "Apple 로그인 인증서 갱신", note: "4번째", who: "지아", tags: [["iOS", "blue"], ["인프라", "gray"]] }],
  done: [{ title: "로그인 실패율 대시보드", note: "1번째 · 작업 3/3", who: "서연", self: true, tags: [["관측", "teal"]] }],
  newEpic: "새 과제",
} as const;

/** The tab strip's words as the app's BrowserArea passes them (browser.title, agentControl, newTab, loading, crashed);
 *  the rest of the DS demo map already matches the app. */
export const TAB_LABELS = { ...TAB_STRIP_LABELS_KO, tabs: "브라우저", working: "버틀러가 사용 중", untitled: "새 탭", loading: "로딩 중", crashed: "탭이 중단됨" };
