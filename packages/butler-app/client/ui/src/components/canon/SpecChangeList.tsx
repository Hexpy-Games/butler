import { diffArrays } from "diff";
import { appCopy } from "@/app/copy.ts";
import { Box, Stack, Tag, Typo } from "@/butler-ds";
import type { SpecChange } from "./specChanges.ts";

const tones = { changed: "warning", removed: "danger", added: "success", moved: "neutral" } as const;
const segmenter = new Intl.Segmenter(undefined, { granularity: "word" });

export function SpecChangeList({ changes }: { changes: SpecChange[] }) {
  const copy = appCopy.canon.mcp;
  return <Stack gap="md" data-test-class="canon-spec-changes">
    {changes.map((change, index) => {
      const { current, proposed } = change;
      const kind = current === undefined ? "added" : proposed === undefined ? "removed" : current === proposed ? "moved" : "changed";
      const words = current !== undefined && proposed !== undefined && current !== proposed
        ? diffArrays(
          [...segmenter.segment(current)].map(item => item.segment),
          [...segmenter.segment(proposed)].map(item => item.segment),
        ) : undefined;
      const wrap = change.kind === "criterion" ? "anywhere" : "pre";
      return <Box key={change.kind === "criterion" ? change.id : index} border="hairline" radius="panel" padding="md" data-test-class="canon-spec-change">
        <Stack gap="md">
          <Stack align="row" cross="center" gap="sm">
            {change.kind === "criterion" ? <Typo.Code>{change.id}</Typo.Code> : <Typo.Body weight="medium">{appCopy.canon.specBody}</Typo.Body>}
            <Tag size="sm" tone={tones[kind]}>{copy.changeKinds[kind]}</Tag>
          </Stack>
          {kind === "moved"
            ? <Typo.Body as="div" wrap={wrap} literal>{current}</Typo.Body>
            : (["current", "proposed"] as const).map(side => change[side] !== undefined && <Stack key={side} gap="xs">
              <Typo.Caption tone="secondary">{side === "current" ? copy.before : copy.after}</Typo.Caption>
              <Typo.Body as="div" wrap={wrap} literal>
                {words ? words.map((part, wordIndex) => {
                  if (side === "current" ? part.added : part.removed) return null;
                  if (!part.added && !part.removed) return part.value.join("");
                  return <Typo.Text key={wordIndex} weight="semibold" tone={part.removed ? "danger" : "success"}>{part.value.join("")}</Typo.Text>;
                }) : change[side]}
              </Typo.Body>
            </Stack>)}
        </Stack>
      </Box>;
    })}
  </Stack>;
}
