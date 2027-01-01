import { useEffect, useId, useState, type ReactNode } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import {
  Button, ButtonContainer, DialogContent, DialogFooter, DialogHeader, DialogTitle,
  ScrollArea, Space, Spinner, Stack, Typo,
} from "@/butler-ds";
import type { useToolImport } from "../imports/useToolImport";
import type { AgentImportSource } from "./agentImportApi";
import { SessionImportNewProjects, SessionImportSelection } from "./SessionImportPicker";
import { SessionImportOutcome, SessionImportProgress } from "./SessionImportOutcome";

export function SessionImportDialog({ tool, source, onClose }: {
  tool: ReturnType<typeof useToolImport>; source: AgentImportSource; onClose: () => void;
}) {
  useAppLocale();
  const copy = appCopy.settings.agentImport;
  const sessions = copy.sessions;
  const flow = tool.sessions;
  const id = useId();
  const [search, setSearch] = useState("");
  const progress = tool.sending || tool.active || flow.starting;
  const undoing = tool.active?.state === "undoing";
  const result = flow.showResult && flow.run?.state === "idle" ? flow.run.result : null;
  const finished = !progress && Boolean(result || tool.settingsFinished);
  const picking = Boolean(flow.run) && !progress && !finished;
  const phase = progress ? undoing ? "undoing" : "importing" : finished ? result?.kind ?? "import" : picking ? "pick" : "loading";
  const folders = new Set(flow.selected.map(item => item.cwd));
  const newProjects = flow.list?.folders.filter(folder => folder.project === "new" && folders.has(folder.path)).map(folder => folder.path) ?? [];
  const retry = flow.retry ?? (picking ? flow.retryList : undefined);
  const undo = result?.kind === "import" && flow.undoableId;
  const showSettingsFailure = finished && result?.kind !== "undo" && tool.settingsFailed;
  const hasError = Boolean(retry || flow.startFailed || showSettingsFailure);

  useEffect(() => {
    const root = document.getElementById(id);
    if (!root) return;
    const first = [...root.querySelectorAll<HTMLElement>("button:not([data-slot=dialog-close]), input")]
      .find(node => !node.hasAttribute("disabled") && node.tabIndex >= 0 && node.getAttribute("aria-disabled") !== "true");
    (first ?? root.querySelector<HTMLElement>("[data-slot=dialog-close]"))?.focus({ preventScroll: true });
  }, [id, phase, hasError]);

  return <DialogContent id={id} size="lg" layout="scroll-body" closeLabel={appCopy.common.close} aria-describedby={undefined}>
    <DialogHeader><DialogTitle>{sessions.title(source.name)}</DialogTitle></DialogHeader>
    <ScrollArea fill>
      <Space size="sm" />
      <Stack gap="sm">
        {showSettingsFailure && <Stack gap="sm" role="alert">
          <Typo.Caption>{sessions.settingsFailed}</Typo.Caption>
          <ButtonContainer size="sm"><Button size="sm" variant="outline" onClick={() => void tool.retrySettings()}>{copy.retry}</Button></ButtonContainer>
        </Stack>}
        {(retry || flow.startFailed) && <Stack gap="sm" role="alert">
          <Typo.Caption>{flow.startFailed ? sessions.conversationsFailed : copy.failed}</Typo.Caption>
          {retry && <ButtonContainer size="sm"><Button size="sm" variant="outline" disabled={flow.busy} onClick={retry}>{copy.retry}</Button></ButtonContainer>}
        </Stack>}
        {progress ? <SessionImportProgress done={tool.done} total={tool.total} undoing={undoing} />
          : finished ? <SessionImportOutcome result={result} settings={tool.settings} undoScope={Boolean(undo)} />
            : picking ? <SessionImportSelection source={source} tool={tool} search={search} onSearch={setSearch} />
              : !retry && <Stack align="row" justify="center" role="status" aria-label={sessions.title(source.name)}><Spinner /></Stack>}
      </Stack>
    </ScrollArea>
    {picking && <SessionImportFooter details={<>
      <SessionImportNewProjects paths={newProjects} />
      <Typo.Caption>{sessions.includesSecrets}</Typo.Caption>
    </>} undo={flow.undoableId ? <Button variant="ghost" disabled={flow.busy} onClick={flow.undo}>{sessions.undoLast}</Button> : undefined}>
      <Button variant="outline" onClick={onClose}>{appCopy.common.cancel}</Button>
      <Button disabled={!tool.count || flow.busy} onClick={() => void tool.start()}>
        {tool.count ? sessions.startCount(tool.count) : copy.run}
      </Button>
    </SessionImportFooter>}
    {progress && !undoing && <DialogFooter>
      <ButtonContainer size="default" justify="end">
        <Button variant="outline" disabled={!tool.active || flow.busy} onClick={() => void flow.stop()}>{sessions.stop}</Button>
      </ButtonContainer>
    </DialogFooter>}
    {finished && <SessionImportFooter undo={undo ? <Button variant="ghost" disabled={flow.busy} onClick={flow.undo}>{sessions.undo}</Button> : undefined}>
      <Button variant="outline" onClick={tool.more}>{copy.more}</Button>
      <Button onClick={() => { tool.more(); onClose(); }}>{sessions.done}</Button>
    </SessionImportFooter>}
  </DialogContent>;
}

function SessionImportFooter({ details, undo, children }: { details?: ReactNode; undo?: ReactNode; children: ReactNode }) {
  return <DialogFooter>
    <Stack gap="sm" grow>
      {details}
      <Stack align="row" gap="sm" wrap justify={undo ? "between" : "end"}>
        {undo && <ButtonContainer size="default">{undo}</ButtonContainer>}
        <ButtonContainer size="default" justify="end" grow>{children}</ButtonContainer>
      </Stack>
    </Stack>
  </DialogFooter>;
}
