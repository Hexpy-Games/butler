import { useEffect, useState } from "react";
import { editCanonPriorities, getCanon, type CanonPriorities, type EpicCard } from "@/app/canonApi.ts";
import { apiErrorCode } from "@/app/api.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { Box, Button, ButtonContainer, Dialog, DialogContent, DialogForm, IconButton, Input, Plus, Stack, Trash2, Typo } from "@/butler-ds";
import { canonWriteFailure } from "./canonFeedback.ts";
export function CanonPriorityDialog({ priorities, onClose, onRefresh, returnFocus }: {
  priorities: CanonPriorities; onClose: () => void; onRefresh: () => Promise<void>; returnFocus: () => void;
}) {
  useAppLocale();
  const copy = appCopy.canon.priority;
  const [stored] = useState(priorities);
  const [levels, setLevels] = useState(stored.levels);
  const [epics, setEpics] = useState<EpicCard[] | null>(null), [busy, setBusy] = useState(false);
  useEffect(() => {
    let active = true;
    void getCanon(stored.project_id).then(canon => {
      if (active) setEpics([...canon.backlog, ...canon.plans.flatMap(plan => plan.works)]);
    }).catch(error => { if (active) void canonWriteFailure(error, onRefresh); });
    return () => { active = false; };
  }, [stored.project_id, onRefresh]);
  const missing = stored.levels.filter(old => !levels.some(item => item.level === old.level)).map(item => item.level);
  const count = epics?.filter(epic => typeof epic.priority === "number" && missing.includes(epic.priority)).length ?? 0;
  const blocked = missing.length > 0 && epics === null;
  const add = () => {
    let level = 0;
    while (levels.some(item => item.level === level)) level++;
    setLevels([...levels, { level, name: "" }].sort((a, b) => a.level - b.level));
  };
  const submit = async () => {
    if (busy || blocked) return;
    setBusy(true);
    try {
      await editCanonPriorities(stored.project_id, {
        expected_revision: stored.revision, levels: levels.map(item => ({ level: item.level, name: item.name.trim() })),
      });
      await onRefresh(); onClose();
    } catch (error) {
      await canonWriteFailure(error, onRefresh);
      if (apiErrorCode(error) === "conflict") onClose();
    } finally { setBusy(false); }
  };
  return <Dialog open onOpenChange={open => { if (!open && !busy) onClose(); }}>
    <DialogContent size="sm" closeLabel={appCopy.canon.close} aria-describedby={undefined}
      onCloseAutoFocus={event => { event.preventDefault(); returnFocus(); }}>
      <Stack onSubmit={event => event.stopPropagation()}>
      <DialogForm dialog title={copy.settings} busy={busy} onSubmit={() => void submit()} footer={<ButtonContainer size="sm" justify="end">
          <Button size="sm" type="button" variant="ghost" disabled={busy} onClick={onClose}>{appCopy.canon.cancel}</Button>
          <Button size="sm" type="submit" disabled={busy || blocked}>{appCopy.canon.save}</Button>
        </ButtonContainer>}>
        {levels.map(item => <Stack key={item.level} align="row" cross="center" gap="sm">
          <Typo.Body numeric="tabular">P{item.level}</Typo.Body>
          <Box grow minWidth="0"><Input aria-label={copy.name(item.level)} placeholder={copy.namePlaceholder} value={item.name} maxLength={32}
            onChange={event => setLevels(levels.map(row => row.level === item.level ? { ...row, name: event.target.value } : row))} /></Box>
          <IconButton type="button" label={copy.remove(item.level)} disabled={busy || levels.length === 1}
            onClick={() => setLevels(levels.filter(row => row.level !== item.level))}><Trash2 size="sm" /></IconButton>
        </Stack>)}
        <ButtonContainer size="sm">
          <Button size="sm" variant="ghost" type="button" disabled={busy || levels.length >= 10} onClick={add}><Plus size="sm" />{copy.add}</Button>
        </ButtonContainer>
        {count > 0 && <Typo.Caption tone="secondary">{copy.affected(count)}</Typo.Caption>}
      </DialogForm>
      </Stack>
    </DialogContent>
  </Dialog>;
}
