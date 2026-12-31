import { appCopy } from "@/app/copy";
import { KeyValueRow, ProgressMeter, Stack, Typo } from "@/butler-ds";
import type { SessionImportResult, SessionImportRun } from "./sessionImportApi";

export function SessionImportProgress({ run }: { run: Exclude<SessionImportRun, { state: "idle" }> }) {
  const copy = appCopy.settings.agentImport.sessions;
  const label = run.state === "importing" ? copy.importing : copy.undoing;
  return <Stack gap="sm">
    <ProgressMeter label={label} ariaLabel={label} value={run.total ? run.done / run.total * 100 : 0}
      meta={`${run.done}/${run.total}`} />
    {run.state === "importing" && <Typo.Caption>{copy.runsInBackground}</Typo.Caption>}
  </Stack>;
}

export function SessionImportOutcome({ result }: { result: SessionImportResult }) {
  const copy = appCopy.settings.agentImport.sessions;
  if (result.kind === "undo") return <Stack gap="sm" role="status">
    <Typo.SectionTitle>{copy.removed(result.removed)}</Typo.SectionTitle>
    {result.kept > 0 && <Typo.Body>{copy.kept(result.kept)}</Typo.Body>}
    {result.new_projects > 0 && <Typo.Body>{copy.keptProjects(result.new_projects)}</Typo.Body>}
  </Stack>;
  const counts = [
    { label: copy.alreadyThere, count: result.already_there },
    { label: copy.unreadable, count: result.unreadable },
    { label: copy.withoutProject, count: result.without_project },
    { label: copy.skippedWithProject, count: result.skipped_with_project },
    { label: copy.createdProjects, count: result.new_projects },
  ];
  const excluded = [copy.excludedItems];
  if (result.hooks > 0) excluded.push(copy.hooks(result.hooks));
  if (result.permission_rules > 0) excluded.push(copy.permissionRules(result.permission_rules));
  return <Stack gap="sm" role="status">
    <Typo.SectionTitle>{copy.imported(result.imported, result.stopped)}</Typo.SectionTitle>
    {counts.filter(item => item.count > 0).map(item => <KeyValueRow key={item.label} label={item.label} value={item.count} />)}
    <Typo.SectionTitle>{copy.excluded}</Typo.SectionTitle>
    <Typo.Caption>{excluded.join(", ")}</Typo.Caption>
  </Stack>;
}
