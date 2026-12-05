import { Fragment, useState } from "react";
import { appCopy } from "@/app/copy.ts";
import { Button, EmptyLine, ScrollArea, Separator, SettingsSection, SkeletonRows, Stack, Typo } from "@/butler-ds";
import { LessonRow } from "./LessonRow";
import { useLessons } from "./hooks/useLessons";

export function LessonsSection() {
  const lessons = useLessons();
  const [editing, setEditing] = useState<string>();
  const copy = appCopy.settings;
  return <SettingsSection id="lessons" kind="form" title={copy.pageSections.lessons} description={copy.pageSectionDescriptions.lessons}>
    {lessons.state === "loading" ? <SkeletonRows rows={2} /> : lessons.state === "error" ?
      <Stack gap="sm"><Typo.Caption tone="secondary" role="alert">{copy.sectionState.error}</Typo.Caption>
        <Button variant="outline" size="sm" onClick={() => { void lessons.reload(); }}>{copy.sectionState.retry}</Button></Stack> : lessons.state === "empty" ?
        <EmptyLine message={copy.memory.lessonsEmpty} /> :
        <ScrollArea maxHeight="sm" dataTestClass="lesson-list"><Stack gap="md">
          {lessons.rows.map((row, index) => <Fragment key={row.id}>
            {index > 0 && <Separator space="none" />}
            <LessonRow row={row} busy={Boolean(lessons.busy)} editing={editing === row.id}
              onEdit={() => setEditing(row.id)} onCancel={() => setEditing(undefined)}
              onToggle={() => { void lessons.toggle(row); }}
              onSave={(when, action) => lessons.save(row, when, action)} />
          </Fragment>)}
        </Stack></ScrollArea>}
  </SettingsSection>;
}
