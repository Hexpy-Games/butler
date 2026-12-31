import { useState } from "react";
import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStateMatrix, ShowcaseStory } from "../../showcase";
import { Briefcase, Clock3, GeneralChat, Globe2, Library, Settings } from "../../components/Icons";
import { NavRail, NavRailItem, NavRailMark } from "./NavRail";
import styles from "./NavRail.showcase.module.css";

export const meta: ShowcaseMeta = {
  title: "NavRail",
  category: "Shell",
  tags: ["navigation", "rail", "icons", "places", "sidebar"],
  status: "beta",
};

const copy = {
  "en-US": { places: "Places", butler: "Butler", chats: "Conversations", projects: "Projects", schedules: "Schedules", browser: "Browser", library: "Library", settings: "Settings", unread: "Unread" },
  "ko-KR": { places: "주요 화면", butler: "버틀러", chats: "대화", projects: "프로젝트", schedules: "예약 작업", browser: "브라우저", library: "서랍", settings: "설정", unread: "읽지 않음" },
} as const;

function Rail({ locale }: ShowcaseRenderContext) {
  const text = copy[locale];
  const [at, setAt] = useState("chats");
  const place = (key: string) => ({ active: at === key, onClick: () => setAt(key) });
  return (
    <div className={styles.frame}>
      <NavRail ariaLabel={text.places} footer={<NavRailItem label={text.settings} icon={<Settings />} onClick={() => undefined} />}>
        <NavRailItem label={text.butler} icon={<NavRailMark />} {...place("butler")} />
        <NavRailItem label={text.chats} icon={<GeneralChat />} tone="indigo" {...place("chats")} />
        <NavRailItem label={text.projects} icon={<Briefcase />} tone="lavender" notice={text.unread} {...place("projects")} />
        <NavRailItem label={text.schedules} icon={<Clock3 />} tone="green" {...place("schedules")} />
        <NavRailItem label={text.browser} icon={<Globe2 />} tone="sky" disabled {...place("browser")} />
        <NavRailItem label={text.library} icon={<Library />} tone="violet" {...place("library")} />
      </NavRail>
    </div>
  );
}

export const stories: ShowcaseStory[] = [
  { name: "The app's places", widths: ["app"], states: ["selected", "disabled"], render: (context) => <Rail {...context} /> },
];

export const stateMatrix: ShowcaseStateMatrix = {
  states: ["default", "hover", "focus-visible", "selected", "disabled"],
  render: ({ locale, state }) => <NavRailItem label={copy[locale].chats} icon={<GeneralChat />} tone="indigo" active={state === "selected"} disabled={state === "disabled"} />,
};
