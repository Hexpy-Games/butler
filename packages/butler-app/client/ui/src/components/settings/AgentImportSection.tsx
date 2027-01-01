import { useState, type ReactNode } from "react";
import { appCopy } from "@/app/copy";
import { Bot, Button, ButtonContainer, Dialog, DialogTrigger, EmptyLine, ListRow, SettingsSection, Spinner, Stack, Typo } from "@/butler-ds";
import type { AgentImportCounts, AgentImportSource } from "./agentImportApi";
import { useAgentImport } from "../imports/useAgentImport";
import { useToolImport } from "../imports/useToolImport";
import { SessionImportDialog } from "./SessionImportDialog";
import { SESSION_IMPORT_SOURCE, type SessionImportRun } from "./sessionImportApi";

type AgentImportFlow = ReturnType<typeof useAgentImport>;

/** One detected tool: name, what it holds and its own import action. */
function AgentRow({ source, flow, run }: {
  source: AgentImportSource; flow: AgentImportFlow; run: SessionImportRun | null;
}) {
  const copy = appCopy.settings.agentImport;
  const empty = !source.instructions && source.servers === 0;
  const conversations = source.key === SESSION_IMPORT_SOURCE;
  const active = conversations && run && run.state !== "idle" ? run : null;
  const description = active
    ? copy.sessions.rowProgress(active.done, active.total, active.state === "undoing")
    : copy.found(source.instructions, source.servers, Boolean(source.conversations));
  const opensDialog = source.conversations || (conversations && (active || run?.state === "idle" && run.undoable));
  const label = `${copy.run} · ${source.name}`;
  return <Stack data-agent-import-source={source.key}>
    <ListRow icon={<Bot size="md" />} title={source.name} description={description} actions={
      <ButtonContainer size="sm">
        {opensDialog ? <DialogTrigger asChild>
          <Button size="sm" variant="outline" aria-label={label}>{copy.run}</Button>
        </DialogTrigger> : <Button size="sm" variant="outline" disabled={flow.busy || empty} aria-label={label}
          onClick={() => void flow.run(source.key)}>{copy.run}</Button>}
      </ButtonContainer>
    } />
  </Stack>;
}

function resultText(result: AgentImportCounts): string {
  const copy = appCopy.settings.agentImport;
  return result.instructions + result.servers === 0
    ? copy.nothingNew
    : copy.result(result.instructions, result.servers, result.needs_secret);
}

/**
 * Other AI tools first, then browsers (Settings; first run uses its own import substeps).
 * Settings adds the memory import as one more row after the detected tools.
 */
export function AgentImportSection({ children }: { children?: ReactNode }) {
  const copy = appCopy.settings.agentImport;
  const flow = useAgentImport(true, true);
  const [open, setOpen] = useState(false);
  const source = flow.sources?.find(source => source.key === SESSION_IMPORT_SOURCE);
  const tool = useToolImport(source, open, flow.reload);
  const imported = flow.sources?.find(source => source.key === flow.selected);
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <SettingsSection id="agent-import" kind="list" title={appCopy.settings.pageSections.agentImport}
        description={copy.purpose} state={flow.sources === null ? "loading" : "ready"}>
        {!flow.result ? (flow.sources?.length
          ? flow.sources.map(source => <AgentRow key={source.key} source={source} flow={flow} run={tool.sessions.run} />)
          : <EmptyLine message={copy.noSources} />) : null}
        {children}
        {flow.busy ? <Stack align="row" gap="sm" cross="center" role="status"><Spinner /><Typo.Text>{copy.importing}</Typo.Text></Stack> : null}
        {flow.result ? <Stack gap="sm" role="status" data-test-class="agent-import-result">
          {/* What was added and any key still to enter; change imported items in their own settings. */}
          <ListRow icon={<Bot size="md" />} title={imported?.name ?? copy.run} description={resultText(flow.result)} />
          <ButtonContainer size="sm">
            <Button size="sm" variant="ghost" disabled={flow.busy} onClick={flow.more}>{copy.more}</Button>
          </ButtonContainer>
        </Stack> : null}
        {flow.error ? <Stack gap="sm" role="alert">
          <Typo.Caption>{copy.failed}</Typo.Caption>
          {flow.selected && !flow.result ? <ButtonContainer size="sm">
            <Button size="sm" variant="outline" disabled={flow.busy} onClick={() => void flow.run(flow.selected!)}>{copy.retry}</Button>
          </ButtonContainer> : null}
        </Stack> : null}
      </SettingsSection>
      {open && source && <SessionImportDialog tool={tool} source={source} onClose={() => setOpen(false)} />}
    </Dialog>
  );
}
