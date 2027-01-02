import { appCopy, useAppLocale } from "@/app/copy";
import {
  AlertCircle, Button, ButtonContainer, CheckCircle2, Circle, IconSlot, KeyValueRow, ListRow, ProgressMeter, Server,
  SetupWizardStepAction, Sparkles, Spinner, Stack, Typo,
} from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { AgentGlyph } from "../../first-run/AgentGlyph";
import type { ImportRun } from "../importRun";
import { FinishActions, WizardError, WizardFrame } from "./WizardFrame";

type Part = ImportRun["parts"][number];

export function RunPage() {
  useAppLocale();
  const { run, server, beginUndo, finish, stop } = useImportWizardStore();
  const { wizard: text, sessions } = appCopy.settings.agentImport;
  if (!run) return null;
  const { stopped } = run;
  const chats = run.parts.find(part => part.kind === "conversations");
  const failed = run.parts.some(part => part.status === "failed");
  const added = run.parts.some(part => broughtIn(part) > 0);
  const onlyClose = failed && !added;
  const title = run.active ? text.runningTitle : stopped ? text.stoppedTitle
    : onlyClose ? text.failedTitle : failed ? text.partialTitle : added ? text.doneTitle : text.nothingNew;
  return <WizardFrame title={title} description={run.active ? (chats ? text.runningBody : undefined) : stopped ? text.stoppedBody : undefined}
    start={!run.active && !onlyClose && server?.state === "idle" && server.undoable
      && server.result?.kind === "import" && server.result.imported > 0 && server.result.imported === chats?.counts?.imported
      ? <Button size="lg" variant="ghost" onClick={beginUndo}>{text.undoChats}</Button> : undefined}
    actions={run.active ? <SetupWizardStepAction disabled={run.stopping || run.stopped} onClick={() => void stop()}>{sessions.stop}</SetupWizardStepAction>
      : onlyClose ? <Button size="lg" onClick={() => finish(true)}>{text.close}</Button> : <FinishActions />}>
    {run.stopFailed && <WizardError message={text.stopFailed} retry={() => void stop()} />}
    {run.active ? <Stack gap="md" role="list">{run.parts.map((part, index) => <Task key={index} part={part} />)}</Stack>
      : <Outcome run={run} />}
  </WizardFrame>;
}

function Task({ part }: { part: Part }) {
  const text = appCopy.settings.agentImport.wizard;
  const done = part.status === "done";
  const running = part.status === "running";
  const failed = part.status === "failed";
  const label = part.kind === "memory" ? text.memory : part.kind === "settings" ? text.partSettings(part.tool.name)
    : text.partChats(part.tool.name, part.counts && !part.counts.stopped ? part.total : part.done, part.total);
  return <Stack align="row" cross="start" gap="md" role="listitem" aria-current={running ? "step" : undefined}>
    <IconSlot size="md" minHeight="line" tone={done || running ? undefined : "tertiary"} aria-hidden="true">
      {done ? <CheckCircle2 size="md" /> : running ? <Spinner size={16} /> : failed ? <AlertCircle size="md" /> : <Circle size="sm" />}
    </IconSlot>
    <Stack gap="sm" grow minWidth="0">
      <Typo.Body tone={done || running ? undefined : "secondary"}>{label}</Typo.Body>
      {failed && broughtIn(part) === 0 && <Typo.Body tone="secondary">{text.notImported}</Typo.Body>}
      {part.kind === "conversations" && running && <ProgressMeter bare value={part.total ? part.done / part.total * 100 : 0}
        ariaLabel={label} />}
    </Stack>
  </Stack>;
}

function broughtIn(part: Part): number {
  if (part.kind === "settings") return (part.counts?.instructions ?? 0) + (part.counts?.servers ?? 0);
  if (part.kind === "conversations") return (part.counts?.imported ?? 0) + (part.counts?.new_projects ?? 0);
  return part.counts?.profiling_enabled ? part.counts.imported_candidate_count + part.counts.promoted_count : 0;
}

function Outcome({ run }: { run: ImportRun }) {
  const { retry, needsKeys, setOpen } = useImportWizardStore();
  const { wizard: text, sessions } = appCopy.settings.agentImport;
  const chats = run.parts.find(part => part.kind === "conversations");
  const memory = run.parts.find(part => part.kind === "memory");
  const tools = new Map(run.parts.flatMap(part => part.kind === "memory" ? [] : [[part.tool.key, part.tool] as const]));
  const counts = chats?.counts;
  const stats = [
    [sessions.alreadyThere, counts?.already_there ?? 0],
    [sessions.unreadable, counts?.unreadable ?? 0],
    [sessions.withoutProject, counts?.without_project ?? 0],
    [sessions.skippedWithProject, counts?.skipped_with_project ?? 0],
  ] as const;
  const excluded = [sessions.excludedItems];
  if (counts?.hooks) excluded.push(sessions.hooks(counts.hooks));
  if (counts?.permission_rules) excluded.push(sessions.permissionRules(counts.permission_rules));
  return <>
    {[...tools.values()].map(tool => {
      const parts = run.parts.filter(part => part.kind !== "memory" && part.tool.key === tool.key);
      return parts.some(part => part.status === "failed") && <WizardError key={tool.key} retry={() => retry(tool.key)}
        message={parts.some(part => broughtIn(part)) ? text.toolPartlyFailed(tool.name) : text.toolFailed(tool.name)} />;
    })}
    {memory?.status === "failed" && <WizardError retry={() => retry(null)} message={text.memoryFailed} />}
    <Stack gap="sm" role="status">
      {[...tools.values()].map(tool => {
        const parts = run.parts.filter(part => part.kind !== "memory" && part.tool.key === tool.key);
        const detail = toolDetail(parts, run.stopped);
        return detail && <ListRow key={tool.key} icon={<AgentGlyph sourceKey={tool.key} />} title={tool.name} description={detail} />;
      })}
      {memory && memory.status !== "failed" && <ListRow icon={<Sparkles size="md" />} title={text.memory}
        description={memory.status === "notImported" ? text.notImported
          : memory.counts?.profiling_enabled && memory.counts.promoted_count ? text.memoryAdded(memory.counts.promoted_count)
            : memory.counts?.profiling_enabled && memory.counts.imported_candidate_count ? text.memoryStored : text.memoryNothing} />}
    </Stack>
    {stats.map(([label, value]) => value > 0 && <KeyValueRow key={label} label={label} value={value} />)}
    {needsKeys.length > 0 && <Stack gap="sm">
      <Typo.SectionTitle>{text.needsKey}</Typo.SectionTitle>
      {needsKeys.map(server => <ListRow key={server.id} icon={<Server size="md" />} title={server.name} description={sessions.servers}
        actions={<ButtonContainer size="sm"><Button size="sm" variant="outline" onClick={() => {
          setOpen(false);
          void useSettingsUIStore.getState().setActiveSection("mcp");
        }}>{text.enterKey}</Button></ButtonContainer>} />)}
    </Stack>}
    {Boolean(counts?.imported) && <Stack gap="sm">
      <Typo.SectionTitle>{sessions.excluded}</Typo.SectionTitle><Typo.Body>{excluded.join(", ")}</Typo.Body>
    </Stack>}
  </>;
}

function toolDetail(parts: Part[], stopped: boolean) {
  const { wizard: text, sessions, found } = appCopy.settings.agentImport;
  const settings = parts.find(part => part.kind === "settings")?.counts;
  const chats = parts.find(part => part.kind === "conversations");
  const result = chats?.counts;
  const detail = [
    settings && (settings.instructions || settings.servers) ? found(Boolean(settings.instructions), settings.servers, false) : null,
    settings && settings.instructions + settings.servers === 0 && settings.instructions_existing + settings.servers_existing > 0
      ? sessions.alreadyImported : null,
    result && chats && stopped && result.imported < chats.total ? text.chatsOf(result.imported, chats.total)
      : result?.imported ? text.chatCount(result.imported) : null,
    result?.new_projects ? sessions.newProjects(result.new_projects) : null,
    parts.some(part => part.status === "notImported") ? text.notImported : null,
  ];
  return detail.filter(Boolean).join(" · ");
}
