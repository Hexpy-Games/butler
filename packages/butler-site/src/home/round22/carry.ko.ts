// The browser scene, as recorded in the real app (.proposal-shots/reference/carry-on-2,
// gpt-6.1-sol, 2026-11-18). Every line below is the app's or the model's own text from that run; only the timing is
// compressed. The sidebar chat hands the site work to a work session (the Steward); its work card steps through the
// plan, 버틀러's tabs show beside the conversation with the browser area closed, and the result comes back to the
// chat as the answer, ending at "작업 보기". There were no permission cards in the run.

export const CARRY = {
  title: "항공사별 기내 캐리어 반입 가능 여부",
  ask: "내 캐리어 55×40×20cm에 9kg인데, 대한항공·아시아나·라이언에어 기내에 들고 탈 수 있어?",
  askTime: "오후 3:13",
  // The first turn: one record (the hand-over), then the work card.
  first: { worked: "9초", time: "오후 3:13" },
  work: {
    title: "항공사별 캐리어 기내 반입 확인",
    // The card's status and its tail (the previous record fading upward, the latest, the hidden count), in order.
    stages: [
      { status: "완료 0/3 · 지금: 대한항공·아시아나 규정 대입, 라이언에어 옵션별 규정 대입", previous: "", latest: "계획 검토", hidden: 0, live: true },
      { status: "완료 0/3 · 지금: 대한항공·아시아나 규정 대입, 라이언에어 옵션별 규정 대입", previous: "계획 검토", latest: "Worker 호출 · Worker 대기", hidden: 7, live: true },
      { status: "완료 1/3 · 지금: 라이언에어 옵션별 규정 대입", previous: "", latest: "작업 진행 확인 · Worker 대기", hidden: 0, live: true },
      { status: "완료 3/3", previous: "작업 진행 확인", latest: "결과 검토 · 작업 리뷰", hidden: 1, live: true },
      { status: "완료됨 · 3/3 단계", previous: "작업 진행 확인", latest: "결과 검토 · 완료", hidden: 1, live: false },
    ],
    view: "작업 보기",
  },
  // 버틀러's tabs (the rail), as titled in the run; the page frames are drawn plainly, not the sites' screens.
  tabs: {
    ryanair: { title: "Ryanair’s Bag Policy – Ryanair Help Centre", site: "help.ryanair.com" },
    koreanair: { title: "Carry-on baggage | Korean Air", site: "koreanair.com" },
    asiana: { title: "휴대 수하물│아시아나항공", site: "flyasiana.com" },
  },
  // The answer, as it streamed: the model's text deltas, in the order and pieces they arrived.
  deltas: ["**대한항공·아시아나는 가능하고", ", 라이언에어는 ‘Priority & 2 Cabin Bags’ 옵션", "이 있어야 가능합니다.** 일반", "석 기준으로 확인했습니다.\n\n대한항공은 개인", " 가방 무", "게도 합", "산하므로, 지금", " 캐리어와", " 함께 가져갈 가", "방을", " 가볍게 꾸", "려야 합니다. 라이언에어의 **‘10", "kg Check-in Bag’은 위탁 옵션**이라,", " 구매해도 캐리", "어를 기내로", " 가져갈 수는 없습니다.\n\n단,", " 말씀하신 캐리어 치수는", " **손잡이·바퀴까지 포함한 실", "측치**여야 합니다. 규", "격 한도에 정확히 맞으니 본체만", " 재셨다면 전체 외", "곽을", " 다시 재보", "세요.\n\n공식 규정: [대한항공](https://www.k", "oreanair.com/contents/plan-your-travel/baggage/carry-on", "-baggage) · [아시아나](https://flyasiana.com", "/C/KR/KO/contents/carry-on-baggage) · [", "라이언에어](https://help.ryanair.com/hc/en-g", "b/articles/12888036565521-Ryanair-s-Bag-Policy)"],
  table: {
    title: "기내 반입 가능 여부",
    columns: ["항공사", "판정", "적용 규정·주의점"],
    rows: [
      ["대한항공 · 일반석", "가능", "55×40×20cm 이내. 개인 가방까지 합계 10kg 이내"],
      ["아시아나 · 일반석", "가능", "55×40×20cm·10kg 이내. 개인 물품 1개 별도 허용"],
      ["라이언에어", "Priority 옵션 필요", "Priority & 2 Cabin Bags: 55×40×20cm·10kg"],
      ["라이언에어 · 무료 허용량", "불가", "좌석 아래 소형 가방 40×30×20cm만 허용"],
    ],
  },
  answer: { worked: "5초", time: "오후 3:18" },
  // The app's own words around them (ko.ts).
  app: { region: "버틀러의 탭", close: "탭 닫기", more: (count: number) => `탭 ${count}개 더 · 브라우저에서 보기`, agentUsing: "버틀러가 조작 중", preparing: "답변 카드 준비 중", browser: "브라우저 보기 · 버틀러가 사용 중", artifacts: "메시지 결과물" },
} as const;
