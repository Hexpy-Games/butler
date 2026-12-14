import { useEffect, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { ButtonContainer, DisclosureRow, Globe2, IconButton, KeyValueRow, LiveTabList, Square, Stack, Typo, X, type AsideLayout } from "@/butler-ds";
import { useButlerStore } from "@/app/store.ts";
import { refreshBackgroundCommands, stopBackgroundCommand, viewBackgroundCommand, type BackgroundCommand } from "@/app/backgroundCommands.ts";
import { notifyStatus } from "@/app/notifications.ts";
import { agentTabCardProps } from "../browser/agentTabCardProps.ts";
import type { BrowserTab } from "../browser/browserBridge.ts";
import { useDocumentVisible, useLiveFrames } from "../browser/useLiveFrames.ts";
import { SessionSection } from "./SessionSection.tsx";

/** Full previews before the overflow row; only these subscribe to live frames. */
const SHOWN_TABS = 3;

/** Mounted by SessionSections only when browser tabs can be opened. */
export function BrowserSection({ layout, session, tabs }: { layout: AsideLayout; session: string; tabs: readonly BrowserTab[] }) {
  useAppLocale();
  const [expanded, setExpanded] = useState(false);
  const documentVisible = useDocumentVisible();
  const content = useRef<HTMLDivElement>(null);
  const [inView, setInView] = useState(false);
  useEffect(() => {
    const element = content.current;
    if (!element) return;
    const observer = new IntersectionObserver(([entry]) => setInView(entry.isIntersecting));
    observer.observe(element);
    return () => observer.disconnect();
  }, [layout]);
  const frames = useLiveFrames((expanded ? tabs : tabs.slice(0, SHOWN_TABS)).map(tab => tab.id), 416, !documentVisible || !inView);
  return <SessionSection id="browser" layout={layout} title={appCopy.sessionInfo.browser} count={tabs.length}>
    <div ref={content}><LiveTabList limit={SHOWN_TABS} expanded={expanded} onExpandedChange={setExpanded}
      labels={{ more: appCopy.sessionInfo.browserMore, less: appCopy.sessionInfo.browserLess,
        overflow: count => appCopy.browser.moreTabs.replace("{count}", String(count)) }}
      tabs={tabs.map(tab => ({ ...agentTabCardProps(session, tab, frames[tab.id]), closeLabel: appCopy.browser.closeTab }))} /></div>
  </SessionSection>;
}

/** One row per background command of this conversation; a running one can stop, one with a port opens in the viewer, and an exited one can be removed. */
export function RunningCommandsSection({ layout, session, commands }: { layout: AsideLayout; session: string; commands: readonly BackgroundCommand[] }) {
  useAppLocale();
  return <SessionSection id="commands" layout={layout} title={appCopy.sessionInfo.commands} count={commands.filter(job => job.running).length}>
    <Stack gap="xs">{commands.map(job => <RunningCommandRow key={job.id} session={session} job={job} />)}</Stack>
  </SessionSection>;
}

function RunningCommandRow({ session, job }: { session: string; job: BackgroundCommand }) {
  const c = appCopy.sessionInfo;
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const openArtifact = useButlerStore(state => state.openArtifact);
  const state = job.running ? c.commandRunning : c.commandExited(job.exit_code);
  const stop = () => {
    setBusy(true);
    void stopBackgroundCommand(session, job.id).catch(() => notifyStatus(c.commandStopFailed, { tone: "error" }))
      .finally(() => { setBusy(false); refreshBackgroundCommands(session); });
  };
  const view = () => void viewBackgroundCommand(session, job.id).then(({ id, url }) => openArtifact({
    id, session_id: session, kind: "web", title: job.command, url, created_at: job.created_at, open_action: "route",
  }, session)).catch(() => notifyStatus(c.commandOpenFailed, { tone: "error" }));
  return <Stack align="row" cross="start" gap="sm" data-test-class="running-command-row" data-command-state={job.running ? "running" : "exited"}>
    <Stack.Item grow minWidth="0">
      <DisclosureRow surface="plain" title={job.command} open={open} onToggle={() => setOpen(value => !value)}
        description={<Typo.Caption as="span" truncate literal>{job.cwd}</Typo.Caption>}>
        <KeyValueRow label={c.commandStatus} value={state} valueTextSize="caption" />
        {job.port !== null && <KeyValueRow label={c.commandPort} value={String(job.port)} valueTextSize="caption" />}
      </DisclosureRow>
    </Stack.Item>
    {/* The SubtaskMark pattern: actions while the job runs; once it exited, its state in words and a remove. */}
    {!job.running && <Typo.Caption tone="tertiary" wrap="nowrap" alignWith="control" shrink={false} data-test-class="running-command-state">{state}</Typo.Caption>}
    <ButtonContainer size="icon-sm" wrap={false} shrink={false}>
      {job.running && job.port !== null && <IconButton label={c.commandOpen} data-test-class="running-command-open" onClick={view}><Globe2 size="sm" /></IconButton>}
      {job.running
        ? <IconButton label={c.commandStop} data-test-class="running-command-stop" disabled={busy} onClick={stop}><Square size="sm" /></IconButton>
        : <IconButton label={c.commandRemove} data-test-class="running-command-remove" disabled={busy} onClick={stop}><X size="sm" /></IconButton>}
    </ButtonContainer>
  </Stack>;
}
