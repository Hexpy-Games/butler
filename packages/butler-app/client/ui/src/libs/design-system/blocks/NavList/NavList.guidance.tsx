import { useState } from "react";
import type { ShowcaseGuidance } from "../../showcase";
import { IconButton } from "../../components/IconButton";
import { ListChecks, MoreHorizontal, Plus } from "../../components/Icons";
import { Stack } from "../../components/Stack";
import { Tag } from "../../components/Tag";
import { NavRow, NavRowSwap } from "../NavRow";
import { Column } from "./fixtures";
import { NavListGroup, NavListHeading, NavListRow, NavListSection, NavListStatus } from "./index";

// #region recipe: Works by plan
function WorksByPlan() {
  const [open, setOpen] = useState(true);
  return (
    <NavListGroup title="Work" actions={<IconButton label="Add work"><Plus size="md" /></IconButton>}>
      <NavListSection icon={<ListChecks />} title="Sprint 12" expanded={open} onToggle={() => setOpen(!open)}>
        <NavListRow indent={1} mark={<NavListStatus status="in_progress" />} description="In progress" title="Tidy the settings window" onClick={() => undefined} />
        <NavListRow indent={1} mark={<NavListStatus status="planned" />} description="Planned" title="Check links on every page" onClick={() => undefined} />
      </NavListSection>
    </NavListGroup>
  );
}
// #endregion

// #region recipe: Conversations by day
function ConversationsByDay() {
  const time = (value: string) => <NavRowSwap rest={<time>{value}</time>}><IconButton label="More"><MoreHorizontal size="md" /></IconButton></NavRowSwap>;
  return (
    <>
      <NavListHeading>Today</NavListHeading>
      <NavListRow title="Settings hierarchy" active actions={time("5m")} onClick={() => undefined} />
      <NavListRow title="Weekly review" unread="Unread" actions={time("2h")} onClick={() => undefined} />
    </>
  );
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "The rows, sections, title and bar of one list column: conversations, projects, or what a project holds.",
  whenToUse: ["A column that lists what the person works in, beside the rail", "Works grouped by plan, conversations grouped by day or group"],
  whenNotToUse: [
    { when: "The app's places as icons", use: "NavRail" },
    { when: "A menu of screens, a settings navigation, a sidebar tree", use: "NavRow" },
    { when: "Rows of data on a page", use: "ListRow" },
  ],
  recipes: [
    { name: "Works by plan", description: "A group names the kind; a section folds, and its line ends at its last row.", render: () => <Column><WorksByPlan /></Column> },
    { name: "Conversations by day", description: "Headings separate the days; the trailing slot shows the time and swaps to the row menu.", render: () => <Column><ConversationsByDay /></Column> },
  ],
  doDont: [
    {
      do: { caption: "The line shows what a section holds; the rows stay one height.", render: () => <Column><WorksByPlan /></Column> },
      dont: { caption: "Deep indents and a tint per level bury the titles.", render: () => <Column><Stack gap="none"><NavRow icon={<ListChecks />} label="Sprint 12" active /><Stack.Item><div style={{ paddingLeft: 48 }}><NavRow label="Tidy the settings window" active /></div></Stack.Item></Stack></Column> },
    },
    {
      do: { caption: "The trailing slot holds one thing.", render: () => <Column><ConversationsByDay /></Column> },
      dont: { caption: "Tags beside a time leave no room for the title.", render: () => <Column><NavListRow title="Settings hierarchy" actions={<><Tag size="sm">Running</Tag><Tag size="sm">Pinned</Tag><time>5m</time></>} /></Column> },
    },
  ],
  content: [
    "A row's title is the record's own name. detail is for a fact that tells two rows apart (the computer it runs on), never a preview of the last message.",
    "Group titles are plain nouns (과제, 대화 / Work, Conversations); a section takes the plan's or the group's name.",
    "Times are short (5분, 2시간 / 5m, 2h). NavAttentionBadge says what is needed in two words (확인 필요 / Your turn).",
    "NavListTitle names what is listed. Inside a project it is the project's name, and its menu switches to another.",
  ],
  accessibility: [
    "A row is named by its title; description says what the mark shows, unread what the dot means.",
    "A section's title row is a button with aria-expanded; the open row has aria-current.",
    "Pass description to a folded section that holds an unread reply, so it is read after the title.",
    "NavDropPanel serves a pointer drag. Offer the same move in the row menu.",
  ],
  tokens: ["--nav-list-pinned-bg", "--sidebar-hover-bg", "--sidebar-selected-bg", "--line-strong", "--accent", "--typo-label-line-height", "--typo-note-size", "--radius-panel"],
};
