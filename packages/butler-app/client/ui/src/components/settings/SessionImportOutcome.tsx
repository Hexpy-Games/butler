import { appCopy } from "@/app/copy";
import { KeyValueRow, ProgressMeter, Stack, Typo } from "@/butler-ds";
import type { AgentImportCounts } from "./agentImportApi";
import type { SessionImportResult } from "./sessionImportApi";

export function SessionImportProgress({ done, total, undoing }: { done: number; total: number; undoing: boolean }) {
  const copy = appCopy.settings.agentImport.sessions;
  const label = undoing ? copy.undoing : copy.importing;
  return <Stack gap="sm">
    <ProgressMeter label={label} ariaLabel={label} value={total ? done / total * 100 : 0} meta={`${done}/${total}`} />
    {!undoing && <Typo.Caption>{copy.runsInBackground}</Typo.Caption>}
  </Stack>;
}

export function SessionImportOutcome({ result, settings, undoScope }: {
  result: SessionImportResult | null | undefined; settings: AgentImportCounts | null; undoScope: boolean;
}) {
  const copy = appCopy.settings.agentImport.sessions;
  if (result?.kind === "undo") return <Stack gap="sm" role="status">
    <Typo.SectionTitle>{copy.removed(result.removed)}</Typo.SectionTitle>
    {result.kept > 0 && <Typo.Body>{copy.kept(result.kept)}</Typo.Body>}
    {result.new_projects > 0 && <Typo.Body>{copy.keptProjects(result.new_projects)}</Typo.Body>}
  </Stack>;
  const instructions = settings?.instructions ?? 0;
  const servers = settings?.servers ?? 0;
  const added = instructions + servers + (result?.imported ?? 0);
  const counts = [
    { label: copy.instructions, count: instructions },
    { label: copy.servers, count: servers },
    { label: copy.conversations, count: result?.imported ?? 0 },
    { label: copy.needsKey, count: settings?.needs_secret ?? 0 },
    { label: copy.settingsExisting, count: (settings?.instructions_existing ?? 0) + (settings?.servers_existing ?? 0) },
    { label: copy.alreadyThere, count: result?.already_there ?? 0 },
    { label: copy.unreadable, count: result?.unreadable ?? 0 },
    { label: copy.withoutProject, count: result?.without_project ?? 0 },
    { label: copy.skippedWithProject, count: result?.skipped_with_project ?? 0 },
    { label: copy.createdProjects, count: result?.new_projects ?? 0 },
  ];
  const excluded = [copy.excludedItems];
  if (result && result.hooks > 0) excluded.push(copy.hooks(result.hooks));
  if (result && result.permission_rules > 0) excluded.push(copy.permissionRules(result.permission_rules));
  return <Stack gap="sm" role="status">
    {(result || settings) && (result?.stopped || added > 0 || !settings?.error) && <Typo.SectionTitle>
      {result?.stopped ? copy.finished(true) : added > 0 ? copy.finished(false) : appCopy.settings.agentImport.nothingNew}
    </Typo.SectionTitle>}
    {counts.filter(item => item.count > 0).map(item => <KeyValueRow key={item.label} label={item.label} value={item.count} />)}
    {result && <>
      <Typo.SectionTitle>{copy.excluded}</Typo.SectionTitle>
      <Typo.Caption>{excluded.join(", ")}</Typo.Caption>
    </>}
    {undoScope && instructions + servers > 0 && <Typo.Caption>{copy.undoScope}</Typo.Caption>}
  </Stack>;
}
