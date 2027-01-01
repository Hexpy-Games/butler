// "Build a screen" recipes: real Butler screens assembled only from DS pieces.
// The viewer shows each recipe's JSX verbatim from its #region block, so the
// code on the page is exactly what renders above it.
import { ActivityHeatmap } from "../../blocks/ActivityHeatmap";
import {
  AdaptiveShell, AdaptiveShellCard, AdaptiveShellRail, AdaptiveShellSidebar, AdaptiveShellTitle, AdaptiveShellWorkspace,
} from "../../blocks/AdaptiveShell";
import {
  ComposerCard, ComposerCardTextarea, ComposerCardToolbar, ComposerCardToolbarSpacer, ComposerSendButton,
} from "../../blocks/ComposerCard";
import { DashboardHeader } from "../../blocks/DashboardHeader";
import { DialogForm } from "../../blocks/DialogForm";
import { DocumentTile } from "../../blocks/DocumentTile";
import { EmptyLine } from "../../blocks/EmptyLine";
import { MarkdownContent } from "../../blocks/MarkdownContent";
import { MessageFooter, MessageRow } from "../../blocks/MessageRow";
import { MetricCard } from "../../blocks/MetricCard";
import { MetricGrid } from "../../blocks/MetricGrid";
import {
  NavListBar, NavListBarButton, NavListGroup, NavListRow, NavListSection, NavListStatus, NavListTitle,
} from "../../blocks/NavList";
import { NavRail, NavRailItem, NavRailMark } from "../../blocks/NavRail";
import { NavRowSwap } from "../../blocks/NavRow";
import { Notice } from "../../blocks/Notice";
import { OverflowActionMenu } from "../../blocks/OverflowActionMenu";
import { SettingsField } from "../../blocks/SettingsField";
import { SettingsHeader } from "../../blocks/SettingsHeader";
import { SettingsPage, SettingsSection } from "../../blocks/SettingsSection";
import { SidebarShell, SidebarStage } from "../../blocks/SidebarShell";
import { TitlebarShell } from "../../blocks/TitlebarShell";
import { WorkActivityBlock } from "../../blocks/WorkActivityBlock";
import { Button } from "../../components/Button";
import { ButtonContainer } from "../../components/ButtonContainer";
import { CopyButton } from "../../components/CopyButton";
import { IconButton } from "../../components/IconButton";
import {
  ArrowLeft, Briefcase, Clock3, FileText, GeneralChat, LayoutDashboard, Library, ListChecks, ListFilter,
  MessageSquarePlus, Plus, Search, Settings, Terminal,
} from "../../components/Icons";
import { Input } from "../../components/Input";
import { PageContainer } from "../../components/PageContainer";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../../components/Select";
import { Skeleton } from "../../components/Skeleton";
import { Stack } from "../../components/Stack";
import { Switch } from "../../components/Switch";
import { Typo } from "../../components/Typo";

// #region recipe: Settings page
export function SettingsPageRecipe() {
  return (
    <PageContainer width="narrow" align="start">
      <Stack gap="2xl">
        <SettingsHeader title="General" description="Language, appearance and notifications." />
        <SettingsPage>
          <SettingsSection id="appearance" kind="form" title="Appearance" description="Applies to every window.">
            <SettingsField id="theme" label="Theme" control={(
              <Select defaultValue="system">
                <SelectTrigger id="theme"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="system">System</SelectItem>
                  <SelectItem value="light">Light</SelectItem>
                  <SelectItem value="dark">Dark</SelectItem>
                </SelectContent>
              </Select>
            )} />
            <SettingsField id="translucent" label="Translucent sidebar" description="Show the desktop behind the sidebar."
              control={<Switch id="translucent" defaultChecked />} />
          </SettingsSection>
          <SettingsSection id="profile" kind="form" title="Profile">
            <SettingsField id="name" label="Display name" control={<Input id="name" defaultValue="Butler" />} />
          </SettingsSection>
        </SettingsPage>
      </Stack>
    </PageContainer>
  );
}
// #endregion

// #region recipe: Conversation turn
export function ConversationTurnRecipe() {
  return (
    <Stack gap="lg">
      <MessageRow role="user">Summarize what changed in the settings pages.</MessageRow>
      <MessageRow role="assistant">
        <WorkActivityBlock title="Reading the settings pages" connected tools={[
          { id: "search", icon: <Search size="md" />, title: "Search: SettingsSection", summaryLabel: "Search" },
          { id: "bash", icon: <Terminal size="md" />, title: "Bash: bun run app:layout:smoke", summaryLabel: "Bash" },
        ]} />
        <MarkdownContent>
          <p>Section headers now sit above their cards, and every field follows one spacing ramp.</p>
        </MarkdownContent>
        <MessageFooter>
          <CopyButton text="Section headers now sit above their cards." label="Copy message" copiedLabel="Copied" />
        </MessageFooter>
      </MessageRow>
      <ComposerCard onSubmit={(event) => event.preventDefault()}>
        <ComposerCardTextarea aria-label="Message" placeholder="Ask for follow-up changes" rows={1} />
        <ComposerCardToolbar>
          <IconButton label="More options"><Plus size="md" /></IconButton>
          <ComposerCardToolbarSpacer />
          <ComposerSendButton aria-label="Send" />
        </ComposerCardToolbar>
      </ComposerCard>
    </Stack>
  );
}
// #endregion

// #region recipe: Sidebar
/** ChatRow, CanonEpicRow: the time gives way to the row's menu on hover and focus. */
function RowMenu({ title, time }: { title: string; time: string }) {
  return (
    <NavRowSwap rest={<Typo.Caption tone="tertiary">{time}</Typo.Caption>}>
      <OverflowActionMenu label={`${title} menu`} items={[
        { label: "Rename", onSelect: () => undefined },
        { label: "Archive", onSelect: () => undefined },
      ]} />
    </NavRowSwap>
  );
}

/** AppRail: the app's places; settings is not a place, so it stands apart. */
function Rail() {
  return (
    <NavRail ariaLabel="Places" footer={<NavRailItem label="Settings" icon={<Settings />} onClick={() => undefined} />}>
      <NavRailItem label="Butler" icon={<NavRailMark />} onClick={() => undefined} />
      <NavRailItem label="Conversations" icon={<GeneralChat />} tone="indigo" onClick={() => undefined} />
      <NavRailItem label="Projects" icon={<Briefcase />} tone="lavender" active onClick={() => undefined} />
      <NavRailItem label="Schedules" icon={<Clock3 />} tone="green" onClick={() => undefined} />
      <NavRailItem label="Library" icon={<Library />} tone="violet" onClick={() => undefined} />
    </NavRail>
  );
}

/** ProjectContents: the works by plan, then the conversations. The dashboard is the project itself, so it stands over them. */
function ProjectColumn() {
  return (
    <SidebarShell surface="list" scrollFade={false} ariaLabel="Website"
      titlebar={<NavListTitle tools={<IconButton label="Filter"><ListFilter size="md" /></IconButton>}>Website</NavListTitle>}
      header={(
        <NavListBar>
          <NavListBarButton icon={<ArrowLeft />} label="Projects" onClick={() => undefined} />
          <NavListBarButton icon={<LayoutDashboard />} label="Dashboard" onClick={() => undefined} />
        </NavListBar>
      )}>
      <NavListGroup title="Works" actions={<IconButton label="New work"><Plus /></IconButton>}>
        <NavListSection icon={<ListChecks />} title="Spring launch" expanded onToggle={() => undefined}>
          <NavListRow indent={1} mark={<NavListStatus status="in_progress" />} title="Pricing page" description="In progress" active
            onClick={() => undefined} actions={<RowMenu title="Pricing page" time="4m" />} />
          <NavListRow indent={1} mark={<NavListStatus status="planned" />} title="Launch post" description="Planned"
            onClick={() => undefined} actions={<RowMenu title="Launch post" time="2h" />} />
        </NavListSection>
      </NavListGroup>
      <NavListGroup title="Conversations">
        <NavListRow title="Copy review" onClick={() => undefined} actions={<RowMenu title="Copy review" time="1d" />} />
      </NavListGroup>
    </SidebarShell>
  );
}

export function SidebarRecipe() {
  return (
    <AdaptiveShell frame="cards" rail leftOpen rightOpen={false}>
      <AdaptiveShellRail><Rail /></AdaptiveShellRail>
      <AdaptiveShellSidebar open><SidebarStage path={["projects", "website"]}><ProjectColumn /></SidebarStage></AdaptiveShellSidebar>
      <AdaptiveShellWorkspace>
        <AdaptiveShellTitle><TitlebarShell title="Pricing page" /></AdaptiveShellTitle>
        <AdaptiveShellCard><EmptyLine message="The open conversation" /></AdaptiveShellCard>
      </AdaptiveShellWorkspace>
    </AdaptiveShell>
  );
}
// #endregion

// #region recipe: Project dashboard
export function DashboardRecipe() {
  return (
    <Stack gap="2xl">
      <DashboardHeader title="butler" action={(
        <Button variant="outline"><MessageSquarePlus size="md" /> New chat</Button>
      )} />
      <MetricGrid>
        <MetricCard label="Open work" value={12} />
        <MetricCard label="Done this week" value={31} trend="up" change="+8" />
        <MetricCard label="Conversations" value={46} />
      </MetricGrid>
      <ActivityHeatmap ariaLabel="Recent activity" startWeekday={1} days={Array.from({ length: 28 }, (_, index) => (
        { id: `day-${index}`, label: `Day ${index + 1}`, count: (index * 5) % 9 }
      ))} />
      <Stack gap="xs">
        <DocumentTile badge="Plan" icon={<FileText size="md" />} title="Settings hierarchy rollout" meta="In review" actionLabel="Open" onOpen={() => undefined} />
        <DocumentTile icon={<FileText size="md" />} title="Design-system spec" meta="specs/design-system.md" actionLabel="Open" onOpen={() => undefined} />
      </Stack>
    </Stack>
  );
}
// #endregion

// #region recipe: Dialog form
export function DialogFormRecipe() {
  return (
    <DialogForm title="New project" description="Name the project and pick its folder." onSubmit={() => undefined}
      footer={(
        <ButtonContainer size="default" justify="end">
          <Button type="button" variant="outline">Cancel</Button>
          <Button type="submit">Create</Button>
        </ButtonContainer>
      )}>
      <SettingsField id="project-name" label="Project name" control={<Input id="project-name" defaultValue="butler-site" />} />
    </DialogForm>
  );
}
// #endregion

// #region recipe: Empty, loading and error states
export function StatesRecipe() {
  return (
    <Stack gap="xl">
      <EmptyLine message="No automations yet." action={<Button size="sm" variant="outline" iconStart={<Plus size="md" />} text="New automation" />} />
      <Stack gap="sm" aria-busy="true">
        <Skeleton label="Loading settings" height="title" width="2/5" />
        <Skeleton height="row" width="full" />
      </Stack>
      <Notice tone="error" title="Could not load the dashboard" message="Check the connection and try again."
        action={<Button variant="outline" text="Retry" />} />
    </Stack>
  );
}
// #endregion
