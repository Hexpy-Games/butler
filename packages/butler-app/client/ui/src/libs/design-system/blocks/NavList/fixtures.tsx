import type { ReactNode } from "react";
import type { ShowcaseRenderContext } from "../../showcase";
import styles from "./NavList.showcase.module.css";

type Locale = ShowcaseRenderContext["locale"];

/** DS Viewer: a column of the app's width. */
export function Column({ children }: { children: ReactNode }) {
  return <div className={styles.column}>{children}</div>;
}

export const LIST_COPY = {
  "en-US": {
    project: "Desktop client", switch: "Switch project", others: ["Website", "Travel plan"], projects: "Projects", dashboard: "Dashboard", filter: "Filter", search: "Search",
    works: "Work", add: "Add work", plan: "Sprint 12", ideas: "Ideas", chats: "Conversations", empty: "New conversation", more: "More", today: "Today", yesterday: "Yesterday",
    rows: [["in_progress", "Tidy the settings window", "In progress"], ["in_review", "Shorten the release notes", "In review"], ["planned", "Check links on every page", "Planned"], ["blocked", "Renew the certificate", "Blocked"], ["done", "Move the icons", "Done"], ["cancelled", "Try a second sidebar", "Cancelled"]],
    talks: ["Settings hierarchy", "Weekly review", "Travel plan"], times: ["5m", "2h", "1d"], unread: "Unread", waiting: "Your turn", move: "Move to",
    detail: "On the other computer",
  },
  "ko-KR": {
    project: "데스크톱 앱", switch: "프로젝트 전환", others: ["홈페이지", "여행 계획"], projects: "프로젝트", dashboard: "대시보드", filter: "필터", search: "검색",
    works: "과제", add: "과제 추가", plan: "스프린트 12", ideas: "아이디어", chats: "대화", empty: "새 대화", more: "더 보기", today: "오늘", yesterday: "어제",
    rows: [["in_progress", "설정 창 다듬기", "진행 중"], ["in_review", "릴리스 노트 줄이기", "검토 중"], ["planned", "모든 페이지 링크 확인", "예정"], ["blocked", "인증서 갱신", "막힘"], ["done", "아이콘 옮기기", "완료"], ["cancelled", "두 번째 사이드바 시험", "취소됨"]],
    talks: ["설정 화면 위계", "주간 회고", "여행 계획"], times: ["5분", "2시간", "1일"], unread: "읽지 않음", waiting: "확인 필요", move: "옮길 곳",
    detail: "다른 컴퓨터에서",
  },
} as const satisfies Record<Locale, unknown>;
