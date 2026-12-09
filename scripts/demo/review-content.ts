export const DEMO_MODEL = "butler-review-demo";
export type SeedChat = { title: string; prompt: string; reply: string };

export const SEED_CHATS: SeedChat[] = [
  {
    title: "회의록 정리",
    prompt: "이번 주 회의록 폴더 정리해줘",
    reply: "회의록 12개를 날짜별로 정리했습니다.\n\n- **12월 1주차**: 기획 회의 3건, 디자인 리뷰 2건\n- **12월 2주차**: 기획 회의 4건, 출시 점검 3건\n\n중복 파일 2개는 `보관` 폴더로 옮겼습니다.",
  },
  {
    title: "제주 3박 4일 일정",
    prompt: "제주 여행 3박 4일 일정 짜줘",
    reply: "제주 3박 4일 일정입니다.\n\n1. **첫째 날**: 공항 도착, 애월 해안도로, 협재 해변\n2. **둘째 날**: 한라산 영실 코스, 서귀포 올레시장\n3. **셋째 날**: 성산일출봉, 우도\n4. **넷째 날**: 동문시장, 공항\n\n이동은 렌터카 기준입니다.",
  },
  {
    title: "가계부 요약",
    prompt: "11월 카드 내역 엑셀에서 항목별로 합계 내줘",
    reply: "11월 카드 내역 합계입니다.\n\n| 항목 | 금액 |\n|---|---|\n| 식비 | 412,300원 |\n| 교통 | 98,600원 |\n| 쇼핑 | 251,000원 |\n| 기타 | 63,200원 |\n\n합계는 825,100원입니다.",
  },
  {
    title: "Downloads PDF summary",
    prompt: "Summarize the PDFs in my Downloads folder",
    reply: "I read the 4 PDFs in Downloads.\n\n- **Lease renewal**: rent goes up 3% from March; reply due Jan 15.\n- **Insurance policy**: covers water damage, $500 deductible.\n- **Conference agenda**: keynote on day 1 at 9:00.\n- **Receipt**: laptop stand, $49.",
  },
  {
    title: "Reply to landlord",
    prompt: "Draft a reply to my landlord about the leaking sink",
    reply: "Here is a draft:\n\n> Hi Sam,\n>\n> The kitchen sink has been leaking under the cabinet since Monday. Could someone take a look this week? I'm home after 5 pm on weekdays.\n>\n> Thanks,\n> Alex",
  },
  {
    title: "Kyoto in 3 days",
    prompt: "Plan a 3-day trip to Kyoto",
    reply: "A 3-day Kyoto plan:\n\n1. **Day 1**: Fushimi Inari early, Gion in the evening\n2. **Day 2**: Arashiyama bamboo grove, Tenryu-ji, Kinkaku-ji\n3. **Day 3**: Nishiki Market, Philosopher's Path, Ginkaku-ji\n\nA 3-day bus pass covers most of it.",
  },
];

export const GENERIC_REPLIES: { ko: string[]; en: string[] } = {
  ko: [
    "이 서버는 심사용 데모라서 정해진 예시 답변만 보냅니다. 실제 버틀러는 사용자의 컴퓨터에서 파일 정리, 문서 작성, 예약 작업 같은 일을 직접 합니다.",
    "데모 답변입니다. 실제 사용 환경에서는 버틀러가 내 컴퓨터의 파일과 앱으로 요청을 처리하고 결과를 이 화면으로 보내 줍니다.",
    "요청을 받았습니다. 이 데모 서버는 예시 답변만 보냅니다.",
  ],
  en: [
    "This is a review demo server, so it answers with sample replies. The real Butler works on your own computer: organizing files, drafting documents, running schedules.",
    "Sample reply. In real use, Butler handles the request with the files and apps on your computer and sends the result to this screen.",
    "Got it. This demo server only sends sample replies.",
  ],
};
