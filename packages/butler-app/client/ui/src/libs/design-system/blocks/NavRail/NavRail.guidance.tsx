import type { ShowcaseGuidance } from "../../showcase";
import { Briefcase, GeneralChat, PencilLine, Settings } from "../../components/Icons";
import { NavRail, NavRailItem, NavRailMark } from "./NavRail";
import styles from "./NavRail.showcase.module.css";

// #region recipe: Places and settings
function Places() {
  return (
    <NavRail ariaLabel="Places" footer={<NavRailItem label="Settings" icon={<Settings />} onClick={() => undefined} />}>
      <NavRailItem label="Butler" icon={<NavRailMark />} onClick={() => undefined} />
      <NavRailItem label="Conversations" icon={<GeneralChat />} tone="indigo" active onClick={() => undefined} />
      <NavRailItem label="Projects" icon={<Briefcase />} tone="lavender" notice="Unread" onClick={() => undefined} />
    </NavRail>
  );
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "The app's places as one column of icons at the window's leading edge.",
  whenToUse: ["Moving between the app's few top places, with the open place's list beside it"],
  whenNotToUse: [
    { when: "The rows of a place: conversations, projects, works", use: "NavList" },
    { when: "Tabs inside a page", use: "Tabs" },
    { when: "A labelled menu of screens", use: "NavRow" },
  ],
  recipes: [{ name: "Places and settings", description: "Butler first, then the places; what is not a place stays in the footer.", render: () => <div className={styles.frame}><Places /></div> }],
  doDont: [
    {
      do: { caption: "Only places, each with its own hue.", render: () => <div className={styles.frame}><Places /></div> },
      dont: { caption: "An action is not a place; it belongs in its list's title.", render: () => <div className={styles.frame}><NavRail><NavRailItem label="New chat" icon={<PencilLine />} /></NavRail></div> },
    },
  ],
  content: [
    "label is the place's name (대화, 프로젝트, 서랍 / Conversations, Projects, Library); it is the tooltip too.",
    "A hue belongs to a place and is used nowhere else. No red, orange or amber.",
    "NavRailMark is Butler's mark, drawn solid for this size; do not use the app icon here.",
  ],
  accessibility: [
    "A nav named by ariaLabel; the open place has aria-current=\"page\".",
    "notice names the dot; a disabled place stays focusable.",
    "onRest is a pointer shortcut only; a click or Enter does the same.",
  ],
  tokens: ["--nav-icon-indigo", "--nav-icon-lavender", "--nav-icon-green", "--nav-icon-sky", "--nav-icon-violet", "--icon-stroke-row", "--sidebar-hover-bg", "--sidebar-selected-bg"],
};
