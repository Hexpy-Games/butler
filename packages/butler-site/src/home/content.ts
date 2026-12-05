// Intro page copy, fixed by the design owner.
export type ProposalLocale = "ko" | "en";

const RELEASES = "https://github.com/Hexpy-Games/butler/releases";

export interface ProposalCopy {
  headline: string;
  sub: string;
  mac: string;
  windows: string;
  unsigned: string;
  featuresTitle: string;
  features: { title: string; line: string }[];
  downloadTitle: string;
  downloads: { name: string; meta: string; action: string; note?: string }[];
  scene: { prompt: string; eyebrow: string; schedule: string; title: string; newChat: string; schedules: string; deny: string; allow: string; send: string };
  releases: string;
}

export const PROPOSAL_COPY: Record<ProposalLocale, ProposalCopy> = {
  ko: {
    headline: "결정은 당신이, 처리는 버틀러가",
    sub: "내 컴퓨터에서 일하는 AI 비서",
    mac: "macOS용 다운로드",
    windows: "Windows용 다운로드",
    unsigned: "Windows 설치 파일은 아직 서명 전입니다",
    featuresTitle: "버틀러가 다른 점",
    features: [
      { title: "내 컴퓨터에서", line: "대화와 파일은 내 컴퓨터에 저장됩니다" },
      { title: "쓰던 모델 그대로", line: "이미 쓰는 AI 계정을 연결합니다" },
      { title: "민감한 정보는 모델 밖에서", line: "결제·로그인 정보는 브라우저가 직접 채웁니다" },
      { title: "밤사이에도", line: "예약 작업은 정한 시간에 알아서 시작합니다" },
    ],
    downloadTitle: "내려받기",
    downloads: [
      { name: "macOS", meta: "Apple 실리콘 · 0.1.0-preview.14", action: "내려받기" },
      { name: "Windows", meta: "x64 · 미리보기", action: "내려받기", note: "Windows 설치 파일은 아직 서명 전입니다" },
    ],
    scene: {
      prompt: "내일 아침 9시에 받은 메일 정리해줘",
      eyebrow: "예약 작업 만들기",
      schedule: "매일 09:00",
      title: "받은 메일 정리",
      newChat: "새 대화",
      schedules: "예약 작업",
      deny: "거절",
      allow: "허용",
      send: "전송",
    },
    releases: RELEASES,
  },
  en: {
    headline: "You decide. Butler handles it.",
    sub: "An AI assistant that works on your computer",
    mac: "Download for macOS",
    windows: "Download for Windows",
    unsigned: "The Windows installer isn't signed yet",
    featuresTitle: "What makes Butler different",
    features: [
      { title: "On your computer", line: "Chats and files stay on your computer" },
      { title: "The model you already use", line: "Connect the AI account you already have" },
      { title: "Secrets stay out of the model", line: "The browser fills payment and sign-in details itself" },
      { title: "Overnight too", line: "Schedules start on their own at the time you set" },
    ],
    downloadTitle: "Download",
    downloads: [
      { name: "macOS", meta: "Apple silicon · 0.1.0-preview.14", action: "Download" },
      { name: "Windows", meta: "x64 · Preview", action: "Download", note: "The Windows installer isn't signed yet" },
    ],
    scene: {
      prompt: "Sort the mail I got, tomorrow at 9 a.m.",
      eyebrow: "Create schedule",
      schedule: "Daily 09:00",
      title: "Sort received mail",
      newChat: "New chat",
      schedules: "Schedules",
      deny: "Deny",
      allow: "Allow",
      send: "Send",
    },
    releases: RELEASES,
  },
};
