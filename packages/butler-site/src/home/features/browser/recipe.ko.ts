// The browser section's everyday case. Its order is the owner's (2026-12-05: the
// request, 버틀러's question "몇 명이서 먹을 건가요?" as the app's question card, "4명", the search, the recipe back with
// photos), and its screens follow the owner's own run of this request in the app (four screenshots, 2026-12-05):
// the work card stepping through the plan, 버틀러's tabs beside the conversation while it browses, then the answer
// (text, the "실제 레시피와 완성 사진" cards, the recipe, the document and "작업 보기" rows).
//
// What is the run's and what is not:
// - The recipe (quantities, steps, the tip) is the app's own answer to this request in that run. "3~4인분" reads
//   "4인분" here, to follow the answer given on the card. The run's personal tone and the user's name are left out.
// - The question card is not from the run: 버틀러 did not ask. It is shown as the owner wants it to behave.
// - The two source pages are invented (example hosts); the run's were real sites, whose names and photos are not ours
//   to show.
// - Photos (./recipe/plate.jpg, pot.jpg): generated pictures (owner 2026-12-06: "사진을 그냥 ai로 생성해서 쓰자"), made
//   with Codex's image generation; no downloaded material, so no credit line. The 공공누리 photos used before are gone.
//   tab-a.jpg and tab-b.jpg are the two invented pages as small pictures, drawn from these photos (scratch script).
import plate from "./recipe/plate.jpg";
import pot from "./recipe/pot.jpg";

export const RECIPE = {
  title: "주말 갈비찜 레시피",
  ask: "주말에 갈비찜 해 먹으려고 했는데 레시피 좀 찾아줘.",
  askTime: "오후 11:14",
  // The app's question card (ask_user): one single-choice question answers at once when an option is picked.
  question: { id: "servings", header: "인원", text: "몇 명이서 먹을 건가요?", type: "single" as const, options: [{ label: "2명" }, { label: "4명" }, { label: "6명 이상" }] },
  picked: 1,
  // ko.ts interfaceDetails.questionPanel / questionAnswer.
  panelLabels: { review: "검토", send: "보내기", next: "다음", back: "이전", skip: "건너뛰기", skipped: "건너뜀", later: "나중에 답하기", pending: "답변 대기", other: "직접 입력…", recommended: "추천", working: "진행 중", select: "선택" },
  answerLabels: { answered: "답변함", skipped: "건너뜀", message: "메시지로 답변함" },
  first: { worked: "8초", time: "오후 11:14" },
  // The work card, in the words the run's card showed.
  work: {
    title: "소갈비찜 레시피",
    stages: [
      { status: "완료 0/2 · 지금: 레시피와 참고 사진 확인", previous: "", latest: "계획 검토", hidden: 0, live: true },
      { status: "완료 0/2 · 지금: 레시피와 참고 사진 확인", previous: "계획 검토", latest: "Worker 호출 · Worker 대기", hidden: 3, live: true },
      { status: "완료 1/2 · 지금: 결과 검토", previous: "", latest: "작업 진행 확인 · Worker 대기", hidden: 0, live: true },
      { status: "완료됨 · 2/2 단계", previous: "결과 검토", latest: "완료 검토 · 완료", hidden: 1, live: false },
    ],
  },
  tabs: {
    a: { title: "소갈비찜 만드는 법 : 집밥수첩", site: "bapsang.example" },
    b: { title: "무 넣은 갈비찜 | 주말식탁", site: "jumalsiktak.example" },
  },
  deltas: ["**4인분 소갈비찜**으로,", " 일반 냄비에서", " 만들 수 있게", " 정리했습니다.", " 참고 사진은", " 두 원본 레시피의", " 완성 사진이고,", " 장보기 분량과", " 조리 순서는", " 서랍에 담아 뒀습니다."],
  cards: {
    title: "실제 레시피와 완성 사진",
    items: [
      { title: "집밥수첩 · 소갈비찜", text: "배와 양파를 갈아 넣은 간장 양념으로 졸이는 갈비찜입니다.", site: "bapsang.example", photo: plate.src },
      { title: "주말식탁 · 무 넣은 갈비찜", text: "무와 당근, 표고버섯을 큼직하게 썰어 넣고 익히는 갈비찜입니다.", site: "jumalsiktak.example", photo: pot.src },
    ],
  },
  recipe: {
    title: "소갈비찜",
    meta: "4인분 · 일반 냄비 · 준비 포함 약 2시간",
    ingredients: "찜용 소갈비 1kg, 무 300g, 당근 1개, 표고버섯 4개, 물 500mL",
    sauce: "진간장 6큰술, 배 ½개와 양파 ½개(갈아서), 설탕 1큰술, 맛술 2큰술, 다진 마늘 1큰술, 후추 약간, 참기름 1큰술",
    how: "만드는 법",
    steps: [
      "갈비는 찬물에 30분 정도 담갔다가, 새로 끓인 물에 5분 데쳐 뼈에 붙은 찌꺼기를 씻어냅니다.",
      "냄비에 갈비와 물, 참기름을 뺀 양념을 넣고 끓입니다. 끓어오르면 중약불로 낮춰 뚜껑을 덮고 50~60분, 갈비가 부드러워질 때까지 익힙니다.",
      "무·당근·표고를 큼직하게 썰어 넣고 20~25분 더 익힙니다. 젓가락이 고기에 부드럽게 들어가면 뚜껑을 열어 국물을 취향껏 졸이고, 불을 끈 뒤 참기름을 넣습니다.",
    ],
    labels: { ingredients: "재료", sauce: "양념" },
  },
  document: "소갈비찜",
  // The document pane's words: ko.ts documents (saved, versions, originalChat, export) and common close. "고기와 채소"
  // is the first ingredient line's name in the run's own document, and "참고한 실제 레시피와 완성 사진" its last heading (owner's
  // screenshot, 2026-12-06). The intro line is written for this scene.
  doc: { saved: "저장됨", versions: "버전 기록", originalChat: "원래 대화", export: "내보내기", close: "닫기", main: "고기와 채소", intro: "일반 냄비로 만드는 4인분 소갈비찜입니다. 장보기 분량과 조리 순서를 한곳에 정리했습니다.", sources: "참고한 실제 레시피와 완성 사진" },
  answer: { worked: "12초", time: "오후 11:21" },
  app: { region: "버틀러의 탭", close: "탭 닫기", more: (count: number) => `탭 ${count}개 더 · 브라우저에서 보기`, agentUsing: "버틀러가 조작 중", browser: "브라우저 보기 · 버틀러가 사용 중" },
} as const;
