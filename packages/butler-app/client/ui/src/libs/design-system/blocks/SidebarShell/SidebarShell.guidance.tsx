import { useState } from "react";
import type { ShowcaseGuidance } from "../../showcase";
import { Stack } from "../../components/Stack";
import { PencilLine, Search, Settings } from "../../components/Icons";
import { NavListRow, NavListTitle } from "../NavList";
import { NavRow } from "../NavRow";
import { SidebarStage } from "./index";
import { SidebarNav, SidebarShell, SidebarTrafficSpace } from "./SidebarShell";

// #region recipe: Sidebar with fixed nav and a scrolling list
function Sidebar() {
  return (
      <SidebarShell ariaLabel="Sidebar" titlebar={<SidebarTrafficSpace />} footer={<NavRow icon={<Settings />} label="Settings" />}
        scrollHeader={(
          <SidebarNav ariaLabel="Sidebar">
            <NavRow icon={<PencilLine />} label="New chat" active />
            <NavRow icon={<Search />} label="Search" />
          </SidebarNav>
        )}>
        {["Desktop client polish", "Weekly review", "Release notes"].map((label) => <NavRow key={label} label={label} />)}
      </SidebarShell>
  );
}
// #endregion

// #region recipe: List column with a way in and back
function ProjectsColumn() {
  const [project, setProject] = useState<string | null>(null);
  return (
    <SidebarStage path={project ? ["projects", project] : ["projects"]}>
      <SidebarShell surface="list" scrollFade={false} ariaLabel={project ?? "Projects"} titlebar={<NavListTitle>{project ?? "Projects"}</NavListTitle>}>
        {project
          ? <NavListRow title="Back to projects" onClick={() => setProject(null)} />
          : ["Website", "Reading"].map((name) => <NavListRow key={name} title={name} onClick={() => setProject(name)} />)}
      </SidebarShell>
    </SidebarStage>
  );
}
// #endregion

/** Viewer frame only: the shell fills its parent's height. */
function Framed() {
  return <div style={{ height: 300 }}><Sidebar /></div>;
}

export const guidance: ShowcaseGuidance = {
  purpose: "The sidebar frame: titlebar space, fixed navigation, a scrolling list with fades, a footer and a density.",
  whenToUse: ["The app sidebar and other sidebar-like navigation columns"],
  whenNotToUse: [
    { when: "Settings navigation lists", use: "SettingsNav" },
    { when: "A scrolling region in content", use: "ScrollArea" },
  ],
  recipes: [{ name: "Sidebar with fixed nav and a scrolling list", description: "Only sessions scroll; direct navigation and the footer stay put.", render: () => <Framed /> },
    { name: "List column with a way in and back", description: "surface=\"list\" beside the rail; SidebarStage pushes the list left on the way in and brings it back.", render: () => <div style={{ height: 300 }}><ProjectsColumn /></div> }],
  doDont: [
    {
      do: { caption: "Density is set once on the shell; rows follow it.", render: () => <Framed /> },
      dont: { caption: "A plain Stack sidebar scrolls the navigation away.", render: () => <Stack gap="xs"><NavRow label="New chat" /><NavRow label="Desktop client polish" /></Stack> },
    },
  ],
  content: [
    "surface=\"list\" is one list beside the rail: its title in the window's title row, its rows on a card joined to the content.",
    "One SidebarShell per SidebarStage; path names where the list stands, so only going in and back moves.",
    "SidebarBrand shows the product or workspace name only.",
    "Row fills come from the surface (see NavRow): the shell's ink tint in AdaptiveShell, the --selection shades on a white base.",
  ],
  accessibility: ["ariaLabel names the navigation landmarks; the scrolling list keeps fades out of the scrollbar."],
  tokens: ["--sidebar-bg", "--mac-sidebar-hover-bg", "--mac-sidebar-selected-bg", "--sidebar-width", "--sidebar-row-height", "--scroll-fade-size", "--sidebar-padding-inline", "--shell-list-bg", "--icon-stroke-row", "--motion-flight"],
};
