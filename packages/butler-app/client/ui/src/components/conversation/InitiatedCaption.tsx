import { initiatedCaption } from "../../../../../../butler-protocol/src/initiated-caption.ts";
import { appCopy, useAppLocale } from "@/app/copy";
import type { InitiatedOrigin } from "@/app/initiatedTypes";
import { Stack, Typo } from "@/butler-ds";

/** What started a reply. Only the name truncates: how many others there were stays visible. */
export function InitiatedCaption({ origin }: { origin: InitiatedOrigin | undefined }) {
  useAppLocale();
  const caption = initiatedCaption(appCopy, origin);
  if (!origin || !caption) return null;
  return (
    <Stack align="row" gap="xs" data-test-class="initiated-caption" data-initiated-kind={origin.kind}>
      <Typo.Caption tone="secondary" truncate shrink minWidth="0" literal>{caption.text}</Typo.Caption>
      {caption.more && <Typo.Caption tone="secondary" wrap="nowrap" shrink={false}>{caption.more}</Typo.Caption>}
    </Stack>
  );
}
