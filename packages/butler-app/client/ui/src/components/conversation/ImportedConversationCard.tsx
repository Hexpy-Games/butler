import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import type { SessionSummaryView } from "@/app/types";
import { Card, DisclosureRow, Stack, Typo } from "@/butler-ds";
import { MessageMarkdown } from "./MessageMarkdown";

export function ImportedConversationCard({ imported }: { imported: NonNullable<SessionSummaryView["imported"]> }) {
  useAppLocale();
  const copy = appCopy.interfaceDetails;
  const [open, setOpen] = useState(false);
  return <Card>
    <Stack gap="sm">
      <Typo.SectionTitle>{copy.importedConversationTitle(imported.program)}</Typo.SectionTitle>
      <Typo.Caption>{copy.importedConversationCaption(imported.turns)}</Typo.Caption>
      {imported.summary && <DisclosureRow surface="plain" title={copy.importedConversationSummary}
        open={open} onToggle={() => setOpen(!open)}>
        <MessageMarkdown text={imported.summary} />
      </DisclosureRow>}
    </Stack>
  </Card>;
}
