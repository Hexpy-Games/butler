import { useEffect, useId, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import {
  Button, ButtonContainer, DialogContent, DialogFooter, DialogHeader, DialogTitle,
  Input, ScrollArea, SegmentedControl, Space, Spinner, Stack, Typo,
} from "@/butler-ds";
import type { useSessionImport } from "../imports/useSessionImport";
import { SessionImportNewProjects, SessionImportPicker } from "./SessionImportPicker";
import { SessionImportOutcome, SessionImportProgress } from "./SessionImportOutcome";
import type { SessionImportDays } from "./sessionImportApi";

const ranges = [30, 90, 0] as const;

export function SessionImportDialog({ flow, program, onClose }: {
  flow: ReturnType<typeof useSessionImport>; program: string; onClose: () => void;
}) {
  useAppLocale();
  const copy = appCopy.settings.agentImport;
  const sessions = copy.sessions;
  const id = useId();
  const [search, setSearch] = useState("");
  const active = flow.run && flow.run.state !== "idle" ? flow.run : null;
  const result = flow.showResult && flow.run?.state === "idle" ? flow.run.result : null;
  const picking = !!flow.run && !active && !result;
  const phase = active?.state ?? result?.kind ?? (picking ? "pick" : "loading");
  const folders = new Set(flow.selected.map(item => item.cwd));
  const newProjects = flow.list?.folders.filter(folder => folder.project === "new" && folders.has(folder.path)).map(folder => folder.path) ?? [];
  const retry = flow.retry ?? (picking ? flow.retryList : undefined);
  const count = flow.selected.length;
  const hasError = Boolean(retry);

  useEffect(() => {
    const root = document.getElementById(id);
    if (!root) return;
    const first = [...root.querySelectorAll<HTMLElement>("button:not([data-slot=dialog-close]), input")]
      .find(node => !node.hasAttribute("disabled") && node.tabIndex >= 0 && node.getAttribute("aria-disabled") !== "true");
    (first ?? root.querySelector<HTMLElement>("[data-slot=dialog-close]"))?.focus({ preventScroll: true });
  }, [id, phase, hasError]);

  return <DialogContent id={id} size="lg" layout="scroll-body" closeLabel={appCopy.common.close} aria-describedby={undefined}>
    <Stack gap="sm">
      <DialogHeader>
        <DialogTitle>{sessions.title(program)}</DialogTitle>
      </DialogHeader>
      {picking && <Stack gap="sm">
        <SegmentedControl ariaLabel={sessions.period} value={String(flow.days)} options={ranges.map(days => ({
          value: String(days), label: days ? sessions.days(days) : sessions.all,
        }))} onValueChange={value => flow.changeDays(Number(value) as SessionImportDays)} />
        <Input type="search" value={search} aria-label={sessions.search} placeholder={sessions.search}
          onChange={event => setSearch(event.target.value)} />
      </Stack>}
    </Stack>
    <ScrollArea fill>
      <Space size="sm" />
      <Stack gap="sm">
        {retry && <Stack gap="sm" role="alert">
          <Typo.Caption>{copy.failed}</Typo.Caption>
          <ButtonContainer size="sm"><Button size="sm" variant="outline" disabled={flow.busy} onClick={retry}>{copy.retry}</Button></ButtonContainer>
        </Stack>}
        {active ? <SessionImportProgress run={active} />
          : result ? <SessionImportOutcome result={result} />
            : picking && flow.list ? <SessionImportPicker list={flow.list} search={search} picks={flow.picks} onPick={flow.pick} />
              : !retry && <Stack align="row" justify="center" role="status" aria-label={sessions.title(program)}><Spinner /></Stack>}
      </Stack>
    </ScrollArea>
    {picking && <DialogFooter>
      <Stack gap="sm" grow>
        <SessionImportNewProjects paths={newProjects} />
        <Typo.Caption>{sessions.includesSecrets}</Typo.Caption>
        <Stack align="row" gap="sm" wrap justify={flow.undoableId ? "between" : "end"}>
          {flow.undoableId && <ButtonContainer size="default">
            <Button variant="ghost" disabled={flow.busy} onClick={flow.undo}>{sessions.undoLast}</Button>
          </ButtonContainer>}
          <ButtonContainer size="default" justify="end" grow>
            <Button variant="outline" onClick={onClose}>{appCopy.common.cancel}</Button>
            <Button disabled={!count || flow.busy} onClick={() => void flow.start()}>
              {count ? sessions.startCount(count) : sessions.start}
            </Button>
          </ButtonContainer>
        </Stack>
      </Stack>
    </DialogFooter>}
    {active?.state === "importing" && <DialogFooter>
      <ButtonContainer size="default" justify="end">
        <Button variant="outline" disabled={flow.busy} onClick={() => void flow.stop()}>{sessions.stop}</Button>
      </ButtonContainer>
    </DialogFooter>}
    {result && <DialogFooter>
      <ButtonContainer size="default" justify="end">
        {result.kind === "import" && flow.undoableId && <Button variant="ghost" disabled={flow.busy} onClick={flow.undo}>{sessions.undo}</Button>}
        <Button variant="outline" onClick={flow.more}>{copy.more}</Button>
        <Button onClick={onClose}>{sessions.done}</Button>
      </ButtonContainer>
    </DialogFooter>}
  </DialogContent>;
}
