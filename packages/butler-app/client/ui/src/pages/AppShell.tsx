import { useDrawerSidebarState } from "@/hooks/useDrawerSidebarState.ts";
import { useImageEditorState } from "@/components/images/imageEditorState";
import { startupPaintReady } from "@/app/startupReady";
import { ErrorBoundary } from "@/components/common/ErrorBoundary.tsx";
import { useEffect } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import {
  AdaptivePanelResizeHandle,
  AdaptiveShell,
  AdaptiveShellChrome,
  AdaptiveShellCard,
  AdaptiveShellTitle,
  AdaptiveShellScrim,
  AdaptiveShellSidebar,
  AdaptiveShellWorkspace,
  AdaptiveShellPeekEdge,
  AdaptiveShellRail,
  useSidebarPeek,
  useAdaptiveDrawer,
  Stack,
  Spinner,
} from "@/butler-ds";
import { WindowChromeLayer } from "@/components/layout/Chrome.tsx";
import { AppRail } from "@/components/lists/AppRail";
import { useListPlace, useListReturn } from "@/components/lists/useListPlace";
import { openSection, useLists, type ListSection } from "@/app/lists";
import { Sidebar } from "@/components/layout/Sidebar.tsx";
import { useOrganizationNotice } from "@/components/space/hooks/useOrganizationNotice";
import { Titlebar } from "@/components/layout/Titlebar.tsx";
import { ConversationConnectionNotice, LiveConnectionNotice } from "@/components/layout/LiveConnectionNotice.tsx";
import { ConversationBrowserFrame } from "@/components/browser/ConversationBrowserFrame";
import type { RightSlotPane } from "@/components/file-viewer/useRightSlot";
import { LibraryDialogHost } from "@/components/library/LibraryDialogHost";
import { CardDragPreview } from "@/components/library/CardDragPreview";
import { HistoryPage } from "@/components/browser/HistoryPage";
import { LibraryPage } from "@/components/browser/LibraryPage";
import { useBrowserShell } from "@/components/browser/useBrowserShell";
import { ElementDragPreview } from "@/components/browser/ElementDragPreview";
import { useElementDrag } from "@/components/browser/elementDrag";
import { TabDragPreview } from "@/components/browser/TabDragPreview";
import { BrowserArea } from "@/components/browser/BrowserArea";
import { PlanOverview } from "@/components/canon/PlanOverview.tsx";
import { ProjectDashboardView } from "@/components/management/ProjectDashboardView.tsx";
import { AutomationsView } from "@/components/management/AutomationsView.tsx";
import { SettingsView } from "@/components/settings/SettingsView.tsx";
import { CommandPalette } from "@/components/command/CommandPalette.tsx";
import { useCommandPaletteHotkey } from "@/components/command/useCommandPaletteHotkey.ts";
import { ProjectRenameDialog } from "@/components/layout/ProjectRenameDialog.tsx";
import { ProjectCreateDialog } from "@/components/layout/ProjectCreateDialog.tsx";
import { SessionRenameDialog } from "@/components/layout/SessionRenameDialog.tsx";
import { SessionObserverDialog } from "@/components/layout/SessionObserverDialog.tsx";
import { AppToaster } from "@/components/common/AppToaster.tsx";
import { ButlerVaultPrompt } from "@/components/vault/ButlerVaultPrompt.tsx";
import { ImageViewerHost } from "@/components/media/ImageViewerHost";
import { chromeEnvironment } from "@/app/chromeEnvironment.ts";
import { nativePlatform } from "@/app/nativeNotifications.ts";
import { appShellTheme } from "@/app/utils.ts";
import {
  selectIsSettingsView,
  useButlerStore,
} from "@/app/store.ts";
import { useAppBootstrap } from "@/hooks/useAppBootstrap.ts";
import { useAgentRuntimeState } from "@/hooks/useAgentRuntimeState.ts";
import { useTextSize } from "@/hooks/useTextSize";
import { useNativeAppearanceTheme } from "@/hooks/useNativeAppearanceTheme.ts";
import { usePortalThemeClasses } from "@/hooks/usePortalThemeClasses.ts";
import { useSystemThemePreference } from "@/hooks/useSystemThemePreference.ts";
import {
  LEFT_PANEL_MAX_WIDTH,
  LEFT_PANEL_MIN_WIDTH,
  usePanelResize,
} from "@/hooks/usePanelResize.ts";
import { useWorkspaceTheme } from "@/hooks/useWorkspaceTheme";
import { useSettingsWindowHost } from "@/components/settings/window/useSettingsWindowHost";
import { FirstRunSetup } from "@/components/first-run/FirstRunSetup.tsx";
import { useOnboardingGate } from "@/hooks/useOnboardingGate.ts";
import { useOnboardingStore } from "@/stores/onboardingStore.ts";
import { landFirstRun } from "./landFirstRun.ts";
import { useNewChatStore } from "@/stores/newChatStore.ts";
import { LegacyDataRecovery } from "@/components/first-run/LegacyDataRecovery.tsx";

export function AppShell() {
  const textSize = useButlerStore((state) => state.settings.text_size);
  useTextSize(textSize);
  useEffect(() => { if (window.butlerApp?.startupIssue === "legacy-data") startupPaintReady(); }, []);
  if (window.butlerApp?.startupIssue === "legacy-data") return <ErrorBoundary scope="legacy-recovery"><LegacyDataRecovery /></ErrorBoundary>;
  return <AppOnboardingShell />;
}

function AppOnboardingShell() {
  useAppLocale();
  const { gate, markComplete } = useOnboardingGate();
  useEffect(() => { if (gate !== "pending" && gate !== "workspace") startupPaintReady(); }, [gate]);
  const rerunOpen = useOnboardingStore((state) => state.rerunOpen);
  const closeRerun = useOnboardingStore((state) => state.closeRerun);
  if (gate === "pending") return <AppBootState />;
  if (gate !== "workspace" || rerunOpen) {
    const mode = rerunOpen ? "rerun" : gate === "consent" ? "consent" : "first-run";
    return (
      <>
        <FirstRunTheme />
        <ErrorBoundary scope="onboarding">
          <FirstRunSetup
            key={mode}
            mode={mode}
            onCancel={closeRerun}
            onComplete={(result) => {
              // The new chat opens before the workspace mounts, so nothing else shows first.
              const enter = () => {
                if (result) useButlerStore.getState().openNewChat();
                markComplete();
                closeRerun();
              };
              if (mode === "first-run") return landFirstRun(enter);
              // Setup run again may have changed the names or the tone the remembered title carries.
              useNewChatStore.setState({ last: null });
              enter();
            }}
          />
        </ErrorBoundary>
        <AppToaster />
      </>
    );
  }
  return <AppWorkspaceShell />;
}

/** No setup or workspace mounts until the authoritative onboarding snapshot arrives. */
function AppBootState() {
  const settings = useButlerStore((state) => state.settings);
  const systemPrefersDark = useSystemThemePreference();
  return (
    <AdaptiveShell leftOpen={false} rightOpen={false}
      theme={appShellTheme(settings, systemPrefersDark)} chromeEnvironment={chromeEnvironment()}
      data-test-class="app-boot" aria-busy="true">
      <AdaptiveShellWorkspace><Stack fill justify="center" cross="center"><Spinner /></Stack></AdaptiveShellWorkspace>
    </AdaptiveShell>
  );
}

/** First-run renders outside the themed workspace, so theme the portal root. */
function FirstRunTheme() {
  const settings = useButlerStore((state) => state.settings);
  const systemPrefersDark = useSystemThemePreference();
  useNativeAppearanceTheme(settings.appearance_theme);
  usePortalThemeClasses(settings, systemPrefersDark);
  return null;
}

function useWorkspacePanels() {
  const leftOpen = useButlerStore((state) => state.leftOpen);
  const setLeftOpen = useButlerStore((state) => state.setLeftOpen);
  const isSettingsView = useButlerStore(selectIsSettingsView);
  const resize = usePanelResize({ leftOpen, setLeftOpen: (value) => setLeftOpen(value) });
  const place = useListPlace();
  const browser = useBrowserShell(resize.shellRef, resize.leftPanelWidth + RAIL_WIDTH, place);
  const drawer = useAdaptiveDrawer(chromeEnvironment());
  const effectiveLeftOpen = leftOpen && (drawer || (place !== null && !browser.autoCollapsed));
  useDrawerSidebarState({ leftOpen, setLeftOpen });
  const peek = useSidebarPeek(resize.shellRef, {
    enabled: !drawer && !effectiveLeftOpen && !isSettingsView,
    open: browser.peek, onOpenChange: browser.setPeek, dismissMs: browser.pinned ? Infinity : undefined,
  });
  useListReturn(peek.open);
  useEffect(() => window.butlerBrowser?.onPointer((point) => {
    if (point) peek.pointerAt(point);
    else peek.pointerOutside();
  }), [peek.pointerAt, peek.pointerOutside]);
  useEffect(() => useElementDrag.subscribe(({ tab, x, y }) => {
    if (tab && x !== undefined && y !== undefined) peek.carriedAt({ x, y });
  }), [peek.carriedAt]);
  const section = useLists(s => s.section);
  const listed = effectiveLeftOpen || peek.open ? section : place;
  return { resize, browser, peek, drawer, effectiveLeftOpen, place, listed,
    isSettingsView, setLeftOpen };
}

/** The icon rail beside the list column (AdaptiveShell `rail`, --shell-rail-width). */
const RAIL_WIDTH = 68;

/** Pressing 대화 or 프로젝트: go there with its list beside it, or float the list where it cannot stand. */
function pressSection(panels: WorkspacePanels, section: ListSection) {
  const { drawer, browser, effectiveLeftOpen, place, setLeftOpen } = panels;
  const lists = useLists.getState();
  const shown = lists.section === section && (effectiveLeftOpen || browser.pinned);
  if (drawer) { lists.show(section); setLeftOpen(true); return; }
  if (effectiveLeftOpen || (place === null && useButlerStore.getState().leftOpen && !browser.autoCollapsed)) {
    if (shown) lists.show(section); else openSection(section);
    return;
  }
  if (!shown && lists.section !== section) lists.show(section);
  if (shown) browser.setPeek(false); else browser.pinPeek();
}

/** Resting on 대화 or 프로젝트 while the list is folded floats it, until the pointer leaves. */
function restOnSection({ browser, peek }: WorkspacePanels, section: ListSection) {
  if (browser.pinned) return;
  const lists = useLists.getState();
  if (lists.section !== section) lists.show(section);
  peek.show();
}

type WorkspacePanels = ReturnType<typeof useWorkspacePanels>;

function AppWorkspaceShell() {
  useAppBootstrap();
  useSettingsWindowHost();
  useAgentRuntimeState();
  useOrganizationNotice();
  useCommandPaletteHotkey();
  const theme = useWorkspaceTheme();
  const panels = useWorkspacePanels();
  const editingImage = useImageEditorState(s => Boolean(s.target));
  const { resize, browser, peek, effectiveLeftOpen, isSettingsView } = panels;
  return (
    <AdaptiveShell frame="cards" ref={resize.shellRef} {...theme}
      chromeEnvironment={chromeEnvironment()} data-test-class="mac-window"
      leftOpen={effectiveLeftOpen} leftPeek={peek.open} rail splitOpen={browser.paneOpen || editingImage}
      compactSidebarFullWidth platform={nativePlatform()} resizing={Boolean(resize.resizingPanel)}
      rightOpen={false} settingsActive={isSettingsView} UNSAFE_style={resize.panelStyle}>
      <AppWorkspaceContent leftOpen={effectiveLeftOpen} floating={peek.open || panels.drawer} onListPress={peek.open ? browser.pinPeek : undefined} pane={browser.pane} chatWidth={browser.chatWidth} />
      <AppWorkspaceControls panels={panels} />
      <AppWorkspaceDialogs />
    </AdaptiveShell>
  );
}

function AppWorkspaceContent({ leftOpen, floating, onListPress, pane, chatWidth }: { leftOpen: boolean; floating: boolean; onListPress?: () => void; pane: RightSlotPane; chatWidth: number }) {
  const view = useButlerStore((state) => state.view);
  const activeChatId = useButlerStore((state) => state.activeChatId);
  const isSettingsView = useButlerStore(selectIsSettingsView);
  if (isSettingsView) return <ErrorBoundary scope="settings"><SettingsView isActive={isSettingsView} /></ErrorBoundary>;
  return <>
    <AdaptiveShellSidebar data-test-class="sidebar-slot" id="butler-left-sidebar" open={leftOpen} onPointerDown={onListPress}>
      <Sidebar floating={floating} />
    </AdaptiveShellSidebar>
    <AdaptiveShellWorkspace data-test-class="workspace">
      <AdaptiveShellTitle><Titlebar sidebarOpen={leftOpen} splitChatWidth={pane ? chatWidth : undefined} /></AdaptiveShellTitle>
      {view.kind === "browser" && window.butlerBrowser ? (
        <Stack fill gap="none"><LiveConnectionNotice /><BrowserArea /></Stack>
      ) : view.kind === "history" ? (
        <AdaptiveShellCard><LiveConnectionNotice /><HistoryPage /></AdaptiveShellCard>
      ) : view.kind === "library" ? (
        <AdaptiveShellCard><LiveConnectionNotice /><LibraryPage /></AdaptiveShellCard>
      ) : view.kind === "automations" || view.kind === "automation-detail" ? (
        <AdaptiveShellCard><LiveConnectionNotice /><ErrorBoundary key={view.kind} scope="schedules"><AutomationsView /></ErrorBoundary></AdaptiveShellCard>
      ) : view.kind === "plan-overview" ? (
        <AdaptiveShellCard><LiveConnectionNotice /><ErrorBoundary key={`${view.projectId}:${view.planId}`} scope="plan-overview"><PlanOverview projectId={view.projectId} planId={view.planId} /></ErrorBoundary></AdaptiveShellCard>
      ) : view.kind === "project-dashboard" ? (
        <AdaptiveShellCard><LiveConnectionNotice /><ErrorBoundary key={view.projectId} scope="project-dashboard"><ProjectDashboardView /></ErrorBoundary></AdaptiveShellCard>
      ) : (
        <ErrorBoundary resetKey={activeChatId} scope="conversation"><ConversationBrowserFrame
          sessionId={activeChatId} pane={pane} chatWidth={chatWidth} notice={<ConversationConnectionNotice />} /></ErrorBoundary>
      )}
    </AdaptiveShellWorkspace>
  </>;
}

function AppWorkspaceControls({ panels }: { panels: WorkspacePanels }) {
  const { resize, browser, peek, drawer, effectiveLeftOpen,
    isSettingsView, place, listed, setLeftOpen } = panels;
  if (isSettingsView) return null;
  return <>
    <AdaptiveShellRail>
      <AppRail listed={listed} onSection={section => pressSection(panels, section)}
        onRest={drawer || effectiveLeftOpen ? undefined : section => restOnSection(panels, section)} onLeave={() => { if (drawer) setLeftOpen(false); else browser.setPeek(false); }} />
    </AdaptiveShellRail>
    {!drawer && !effectiveLeftOpen && <AdaptiveShellPeekEdge onPeek={peek.show} />}
    {effectiveLeftOpen && <AdaptivePanelResizeHandle
      aria-label={appCopy.titlebar.resizeLeftPanel} hint={appCopy.titlebar.dragToResize}
      aria-orientation="vertical" aria-controls="butler-left-sidebar"
      aria-valuemax={LEFT_PANEL_MAX_WIDTH} aria-valuemin={LEFT_PANEL_MIN_WIDTH} aria-valuenow={resize.leftPanelWidth}
      data-test-class="panel-resize-handle left-panel-resize-handle" side="left"
      onKeyDown={(event) => resize.handlePanelResizeKeyDown("left", event)}
      onPointerDown={(event) => resize.beginPanelResize("left", event)} />}
    <AdaptiveShellScrim label={appCopy.titlebar.hideLeftPanel}
      open={effectiveLeftOpen}
      onDismiss={() => setLeftOpen(false)} />
    <AdaptiveShellChrome>
      <WindowChromeLayer leftOpen={effectiveLeftOpen} onToggle={() => {
        if (drawer || (!browser.autoCollapsed && place !== null)) setLeftOpen((value) => !value);
        else if (peek.open) browser.setPeek(false);
        else browser.pinPeek();
      }} />
    </AdaptiveShellChrome>
  </>;
}

function AppWorkspaceDialogs() {
  const commandOpen = useButlerStore((state) => state.commandOpen);
  const projectCreateDialogOpen = useButlerStore((state) => state.projectCreateDialogOpen);
  const renameProject = useButlerStore((state) => state.renameProject);
  const renameSession = useButlerStore((state) => state.renameSession);
  return <>
    <CommandPalette open={commandOpen} />
    {projectCreateDialogOpen && <ProjectCreateDialog />}
    {renameProject && <ProjectRenameDialog />}
    {renameSession && <SessionRenameDialog />}
    <SessionObserverDialog />
    <ButlerVaultPrompt />
    <ElementDragPreview />
    <TabDragPreview />
    <CardDragPreview />
    <LibraryDialogHost />
    <ImageViewerHost />
    <AppToaster />
  </>;
}
