import { useEffect, useId, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { ButtonContainer, CheckCircle2, CircleAlert, Collapsible, DisclosureRow, Globe2, IconButton, IconSlot, KeyValueRow, LiveTabList, Spinner, Square, Stack, Typo, X, type AsideLayout } from "@/butler-ds";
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
  return <SessionSection id="commands" layout={layout} title={appCopy.sessionInfo.commands} count={commands.length}>
    <Stack gap="xs">{commands.map(job => <RunningCommandRow key={job.id} session={session} job={job} />)}</Stack>
  </SessionSection>;
}

/** The job's state as one passive mark on the row, the SubtaskMark way. */
function CommandMark({ job }: { job: BackgroundCommand }) {
  const c = appCopy.sessionInfo;
  const label = job.running ? c.commandRunning : c.commandExited(job.exit_code);
  const glyph = job.running ? <Spinner size={16} />
    : job.exit_code === 0 ? <CheckCircle2 size="md" />
    : <Typo.Text as="span" tone="danger"><CircleAlert size="md" /></Typo.Text>;
  return <IconSlot size="md" minHeight="line" passive tone="tertiary" role="status" aria-label={label} data-test-class="running-command-mark">{glyph}</IconSlot>;
}

function RunningCommandRow({ session, job }: { session: string; job: BackgroundCommand }) {
  const c = appCopy.sessionInfo;
  const details = useId();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const openArtifact = useButlerStore(state => state.openArtifact);
  const stop = () => {
    setBusy(true);
    void stopBackgroundCommand(session, job.id).catch(() => notifyStatus(c.commandStopFailed, { tone: "error" }))
      .finally(() => { setBusy(false); refreshBackgroundCommands(session); });
  };
  const view = () => void viewBackgroundCommand(session, job.id).then(({ id, url }) => openArtifact({
    id, session_id: session, kind: "web", title: job.title ?? job.command, url, created_at: job.created_at, open_action: "route",
  }, session)).catch(() => notifyStatus(c.commandOpenFailed, { tone: "error" }));
  const wake = job.running && job.wake ? (job.wake === "exit" ? c.commandWakeExit : c.commandWakeOutput) : null;
  return <Stack gap="none" data-test-class="running-command-row" data-command-state={job.running ? "running" : "exited"}>
    <Stack align="row" cross="start" gap="sm">
      <Stack.Item grow minWidth="0">
        <DisclosureRow surface="plain" reveals controlsId={details} open={open} onToggle={() => setOpen(value => !value)}
          icon={<CommandMark job={job} />} title={<Typo.Caption tone="secondary" weight="medium" literal>{job.title ?? job.command}</Typo.Caption>}
          description={<Typo.Caption as="span" truncate literal>{wake ? `${wake} · ${job.cwd}` : job.cwd}</Typo.Caption>} />
      </Stack.Item>
      <ButtonContainer size="icon-sm" wrap={false} shrink={false}>
        {job.running && job.port !== null && <IconButton label={c.commandOpen} data-test-class="running-command-open" onClick={view}><Globe2 size="sm" /></IconButton>}
        {job.running
          ? <IconButton label={c.commandStop} opticalAlign="end" data-test-class="running-command-stop" disabled={busy} onClick={stop}><Square size="sm" /></IconButton>
          : <IconButton label={c.commandRemove} opticalAlign="end" data-test-class="running-command-remove" disabled={busy} onClick={stop}><X size="sm" /></IconButton>}
      </ButtonContainer>
    </Stack>
    {/* Full width under the row, values on the card's edge like the other session-info facts. */}
    <Collapsible open={open} id={details}>
      {job.title && <KeyValueRow label={c.command} value={null} description={<Typo.Caption as="span" wrap="anywhere" literal>{job.command}</Typo.Caption>} />}
      <KeyValueRow label={c.folder} value={null} description={<Typo.Caption as="span" wrap="anywhere" literal>{job.cwd}</Typo.Caption>} />
      {job.port !== null && <KeyValueRow label={c.commandPort} value={String(job.port)} valueTextSize="caption" />}
      {!job.running && job.exit_code !== null && <KeyValueRow label={c.commandExitCode} value={String(job.exit_code)} valueTextSize="caption" />}
    </Collapsible>
  </Stack>;
}
