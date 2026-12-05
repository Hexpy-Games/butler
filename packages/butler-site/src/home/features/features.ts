// The feature pages, in the navigation's order. One entry per page: its address under /features/, its short name
// (sub-navigation), the title its main-page section carries, the name the browser tab shows and the short line under
// its name in the 기능 menu, each in Korean and in English.
import type { Lang } from "../lang";

export interface Feature {
  slug: "local" | "tasks" | "models" | "browser" | "memory" | "projects" | "environments" | "mobile" | "security";
  name: string;
  title: string;
  page: string;
  blurb: string;
  /** The page's summary for search results and link previews. */
  description: string;
}

const KO: readonly Feature[] = [
  { slug: "local", name: "내 컴퓨터", title: "내 컴퓨터에서 일하니까.", page: "내 컴퓨터에서 일하기", blurb: "내 데이터는 내 컴퓨터에", description: "버틀러는 내 컴퓨터에서 일합니다. 대화와 기억, 파일은 이 컴퓨터에 저장되고, 로컬 모델을 쓰면 대화도 밖으로 나가지 않습니다." },
  { slug: "tasks", name: "맡기기", title: "할 일은 말로, 나머지는 버틀러가.", page: "맡기기와 예약 작업", blurb: "지금, 또는 정한 시간마다", description: "지금 부탁하거나 정한 시간마다 맡깁니다. 오래 걸리는 일은 대화와 따로 실행되고, 예약 작업은 자리에 없어도 정한 시간에 시작합니다." },
  { slug: "models", name: "모델", title: "외부 모델 없이도 움직이는 나만의 에이전트.", page: "모델 연결", blurb: "로컬 모델부터 ChatGPT까지", description: "Ollama 같은 로컬 모델부터 ChatGPT, Claude, Gemini까지 연결합니다. 기억과 지침은 버틀러가 보관하므로 모델을 바꿔도 하던 일이 이어집니다." },
  { slug: "browser", name: "브라우저", title: "백문이 불여일견, 버틀러 브라우저.", page: "버틀러 브라우저", blurb: "버틀러가 직접 다루는 브라우저", description: "버틀러 브라우저에서 웹사이트를 둘러보고, 버틀러에게 조작을 맡기고, 보고 있는 것을 가리켜 바로 물어봅니다. 비밀번호는 모델에 전달되지 않습니다." },
  { slug: "memory", name: "기억", title: "쓸수록 나를 알아가는 버틀러.", page: "지침과 기억", blurb: "규칙과 기억은 이 컴퓨터에", description: "정해 둔 지침을 대답할 때마다 따르고, 대화에서 기억할 것을 골라 이 컴퓨터에 남깁니다. 새 대화를 열 때마다 나를 다시 설명하지 않아도 됩니다." },
  { slug: "projects", name: "프로젝트", title: "캐논으로 진두지휘.", page: "프로젝트 관리", blurb: "계획과 과제, 보드", description: "프로젝트 캐논에 계획을 만들고 과제를 등록하면 버틀러가 과제를 수행하고 보드에 바로 반영합니다. Canon MCP로 다른 에이전트 도구와도 함께 씁니다." },
  { slug: "environments", name: "실행 환경", title: "일은 저 컴퓨터에서, 대화는 이 화면에서.", page: "실행 환경", blurb: "다른 컴퓨터에서 대화 실행", description: "SSH로 접속하는 다른 컴퓨터에서 버틀러의 대화를 실행합니다. 설치는 버틀러가 끝내고, 대화는 지금 쓰는 화면에서 이어집니다." },
  { slug: "mobile", name: "스마트폰 앱", title: "자리를 떠나도 손안에 있는 버틀러.", page: "스마트폰 버틀러 앱", blurb: "스마트폰으로 내 버틀러에 연결", description: "스마트폰의 버틀러 앱에서 내 컴퓨터의 버틀러와 대화하고, 맡긴 일을 확인하고, 승인합니다. 출시 준비 중입니다." },
  { slug: "security", name: "금고·보안", title: "안 보이는 곳에서도 보안을 챙기는 법.", page: "버틀러 금고와 보안", blurb: "금고와 권한, 격리", description: "비밀번호와 카드, API 키는 암호화해서 내 컴퓨터의 버틀러 금고에 보관합니다. AI는 비밀번호를 받지 않고, 명령은 운영체제의 격리 안에서 실행됩니다." },
];

const EN: readonly Feature[] = [
  { slug: "local", name: "Your computer", title: "Because it works on your computer.", page: "Working on your computer", blurb: "Your data stays on your computer", description: "Butler works on your computer. Chats, memories and files are stored on it, and with a local model your chats never leave it either." },
  { slug: "tasks", name: "Hand off", title: "Say what you need. Butler does the rest.", page: "Tasks and schedules", blurb: "Now, or at the times you set", description: "Ask now, or hand it off on a schedule. Long jobs run apart from the chat, and schedules start at the set time even when you are away." },
  { slug: "models", name: "Models", title: "An agent of your own that runs without outside models.", page: "Connecting models", blurb: "From local models to ChatGPT", description: "Connect anything from a local model in Ollama to ChatGPT, Claude and Gemini. Butler keeps your memory and instructions, so work carries on when you switch models." },
  { slug: "browser", name: "Browser", title: "Seeing is believing: Butler Browser.", page: "Butler Browser", blurb: "The browser Butler drives itself", description: "Browse in Butler Browser, let Butler drive it, and point at what you are looking at to ask about it. Your passwords never reach the model." },
  { slug: "memory", name: "Memory", title: "A Butler that knows you better the more you use it.", page: "Instructions and memory", blurb: "Rules and memories stay on this computer", description: "Butler follows your instructions in every answer and keeps what is worth remembering from your chats on this computer, so you never explain yourself twice." },
  { slug: "projects", name: "Projects", title: "Run the show with Canon.", page: "Project management", blurb: "Plans, epics and the board", description: "Make a plan in the project's Canon and add epics. Butler works through them and the board updates as it goes. Canon MCP brings other agent tools to the same board." },
  { slug: "environments", name: "Environments", title: "The work runs over there. The chat stays right here.", page: "Environments", blurb: "Run a chat on another computer", description: "Run Butler chats on another computer you reach over SSH. Butler does the installing, and the chat stays on the screen you are using." },
  { slug: "mobile", name: "Phone app", title: "Step away, and Butler is still in your hand.", page: "Butler for your phone", blurb: "Reach your Butler from your phone", description: "Chat with the Butler on your computer from the Butler app on your phone, check on the work you handed off, and approve it. Coming soon." },
  { slug: "security", name: "Vault & security", title: "Security, even where you can't see it.", page: "Butler Vault and security", blurb: "The vault, permissions and isolation", description: "Passwords, cards and API keys are encrypted in the Butler Vault on your computer. The AI never receives a password, and commands run inside the operating system's sandbox." },
];

export const features = (lang: Lang = "ko"): readonly Feature[] => (lang === "en" ? EN : KO);

export function feature(slug: Feature["slug"], lang: Lang = "ko"): Feature {
  return features(lang).find((item) => item.slug === slug)!;
}

/** The page after this one; the last wraps to the first. */
export function nextFeature(slug: Feature["slug"], lang: Lang = "ko"): Feature {
  const list = features(lang);
  return list[(list.findIndex((item) => item.slug === slug) + 1) % list.length]!;
}

/** The site's root for a language: `/` or `/en/`. */
export function homeHref(base: string, lang: Lang = "ko"): string {
  return `${base.replace(/\/?$/u, "/")}${lang === "en" ? "en/" : ""}`;
}

export function featureHref(base: string, slug: Feature["slug"], lang: Lang = "ko"): string {
  return `${homeHref(base, lang)}features/${slug}/`;
}

/** One entry of a page's index: the chapter's anchor and the line that names it. */
export interface ChapterLink {
  id: string;
  label: string;
}
