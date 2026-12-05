import { Fragment, useState } from "react";
import { appCopy } from "@/app/copy.ts";
import { Button, DisclosureRow, EmptyLine, ExpandableText, IconButton, ScrollArea, Separator, SkeletonRows, Spinner, Stack, Trash2, Typo } from "@/butler-ds";
import { useLessons } from "./hooks/useLessons";

export function LessonsSection() {
  const lessons = useLessons();
  const [open, setOpen] = useState(false);
  const copy = appCopy.settings;
  return <>
    {lessons.state === "loading" ? <SkeletonRows rows={2} /> : lessons.state === "error" ?
      <Stack gap="sm"><Typo.Caption tone="secondary" role="alert">{copy.sectionState.error}</Typo.Caption>
        <Button variant="outline" size="sm" onClick={() => { void lessons.reload(); }}>{copy.sectionState.retry}</Button></Stack> : lessons.state === "empty" ?
        <EmptyLine message={copy.memory.lessonsEmpty} /> :
        <DisclosureRow title={copy.memory.lessonsInUse} count={lessons.rows.length} open={open} onToggle={() => setOpen(!open)} data-test-class="lessons-disclosure">
          <ScrollArea maxHeight="sm" dataTestClass="lesson-list"><Stack gap="md">
            {lessons.rows.map((row, index) => <Fragment key={row.id}>
              {index > 0 && <Separator space="none" />}
              <Stack align="row" cross="start" gap="md" data-test-class="lesson-row">
                <Stack.Item grow minWidth="0"><ExpandableText id={`lesson-text-${row.id}`} collapsedLines={1}
                  meta={row.project_name ? `${row.project_name} · ${row.when}` : row.when}>{row.do}</ExpandableText></Stack.Item>
                <IconButton label={lessons.deleting ? `${appCopy.common.delete} · ${copy.memory.deleting}` : appCopy.common.delete}
                  disabled={Boolean(lessons.deleting)} aria-busy={lessons.deleting === row.id || undefined} aria-describedby={`lesson-text-${row.id}`}
                  onClick={() => { void lessons.remove(row); }}>
                  {lessons.deleting === row.id ? <Spinner size={14} /> : <Trash2 size="md" />}
                </IconButton>
              </Stack>
            </Fragment>)}
          </Stack></ScrollArea>
        </DisclosureRow>}
  </>;
}
