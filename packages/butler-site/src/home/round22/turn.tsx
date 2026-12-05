// Round 25: the pieces of a recorded turn that the browser scenes share. A sidebar chat
// hands site work to a work session; its card (the app's StewardParentProgress) steps through the plan, and the
// result comes back as an answer: the model's text streamed in the pieces it arrived in, its answer cards, and the
// "작업 보기" row. Everything is the app's own blocks; the scenes pass the recorded strings.
import {
  BlockActionFrame, ButtonContainer, CopyButton, Eye, IconButton, InlineReference, MarkdownContent, MarkdownTable, MessageFooter, MoreHorizontal, Skeleton, Stack,
  SurfacePanel, Typo, WorkActivityDisclosure,
} from "@/butler-ds";
import markdown from "@/butler-ds/blocks/MarkdownContent/MarkdownContent.module.css";
import { Fragment } from "react";
import { APP } from "./copy";
import { hide, show, type script } from "./engine";
import { StatusLine } from "./parts";
import { L } from "../lang";

export const nothing = () => undefined;
/** The app's words around a turn (ko.ts). */
export const TURN = {
  working: (seconds: number) => L(`응답 생성 중 · 0분 ${seconds}초`, `Generating response · 0m ${seconds}s`), preparing: L("답변 카드 준비 중", "Preparing answer cards"), more: L("더 보기", "More"), copy: L("복사", "Copy"), saveToLibrary: L("서랍에 저장", "Save to library"), savedToLibrary: L("서랍에 저장했어요", "Saved to library"), copiedCard: L("복사했어요", "Copied"),
  makeDocument: L("문서로 만들기", "Make a document"), progressDetails: L("진행 상세 보기", "View progress details"), artifacts: L("메시지 결과물", "Message artifacts"), viewWork: L("작업 보기", "View work"), showMore: L("더 보기", "More"), showLess: L("접기", "Show less"),
  open: (site: string) => L(`${site} 페이지 열기`, `Open ${site} page`),
};

/** A value the scenario sets and one part reads. Setting the same value again changes nothing. */
export function store<T>(initial: T) {
  let value = initial;
  const listeners = new Set<() => void>();
  return { get: () => value, set: (next: T) => { if (next === value) return; value = next; for (const listener of listeners) listener(); }, subscribe: (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; } };
}
export type Store<T> = ReturnType<typeof store<T>>;

// The answer as it streamed: the recorded deltas, cut into the spans each one revealed. Bold and paragraphs follow
// the markdown; a link shows once it is whole, as the renderer only makes a link of a closed one.
interface Piece { key: string; text: string; bold: boolean; href?: string }
interface Paragraph { key: string; pieces: Piece[] }
export interface StreamPlan { paragraphs: Paragraph[]; cues: string[][] }
export function streamPlan(deltas: readonly string[]): StreamPlan {
  const raw = deltas.join("");
  const deltaAt: number[] = [];
  deltas.forEach((delta, index) => { for (let char = 0; char < delta.length; char += 1) deltaAt.push(index); });
  const paragraphs: Paragraph[] = [{ key: "ap.0", pieces: [] }];
  const cues: string[][] = deltas.map(() => []);
  const count = new Map<number, number>();
  let bold = false;
  const add = (delta: number, text: string, href?: string) => {
    const paragraph = paragraphs[paragraphs.length - 1]!;
    const last = paragraph.pieces[paragraph.pieces.length - 1];
    if (last && !href && !last.href && last.bold === bold && last.key.startsWith(`ans.${delta}.`)) { last.text += text; return; }
    const index = count.get(delta) ?? 0;
    count.set(delta, index + 1);
    const piece = { key: `ans.${delta}.${index}`, text, bold, href };
    if (paragraph.pieces.length === 0) cues[delta]!.push(paragraph.key);
    paragraph.pieces.push(piece);
    cues[delta]!.push(piece.key);
  };
  for (let at = 0; at < raw.length;) {
    if (raw.startsWith("\n\n", at)) { paragraphs.push({ key: `ap.${paragraphs.length}`, pieces: [] }); at += 2; continue; }
    if (raw.startsWith("**", at)) { bold = !bold; at += 2; continue; }
    if (raw[at] === "[") {
      const middle = raw.indexOf("](", at), end = raw.indexOf(")", middle);
      add(deltaAt[end]!, raw.slice(at + 1, middle), raw.slice(middle + 2, end));
      at = end + 1;
      continue;
    }
    add(deltaAt[at]!, raw[at]!);
    at += 1;
  }
  return { paragraphs, cues };
}

export function StreamText({ plan }: { plan: StreamPlan }) {
  return (
    <MarkdownContent>
      {plan.paragraphs.map((paragraph) => (
        <p className="n-stream" data-k={paragraph.key} key={paragraph.key}>
          {paragraph.pieces.map((piece) => {
            const text = piece.href ? <InlineReference href={piece.href} kind="external">{piece.text}</InlineReference> : piece.bold ? <strong>{piece.text}</strong> : piece.text;
            return <span className={`n-chunk ${markdown.streamChunk ?? ""}`} data-k={piece.key} key={piece.key}>{text}</span>;
          })}
        </p>
      ))}
    </MarkdownContent>
  );
}

const BLOCK_ACTIONS = [{ label: TURN.saveToLibrary, onSelect: nothing }, { label: TURN.makeDocument, onSelect: nothing }, { label: TURN.copy, onSelect: nothing }];
/** An answer block's frame: its title and the ⋯ the app shows on hover. */
export function Block({ title, children }: { title: string; children: React.ReactNode }) {
  return <BlockActionFrame actions={BLOCK_ACTIONS} actionsLabel={TURN.more} level="block" title={title}>{children}</BlockActionFrame>;
}

/** A table answer as the app draws it (AnswerTable): rows `${k}.row<i>` arrive one by one over a skeleton row `${k}.skel`. */
export function TableBlock({ k, title, columns, rows }: { k: string; title: string; columns: readonly string[]; rows: readonly (readonly string[])[] }) {
  return (
    <Block title={title}>
      <MarkdownContent>
        <MarkdownTable>
          <thead><tr>{columns.map((column) => <th key={column} scope="col"><Typo.Text as="div" maxWidth="full" weight="medium" wrap="normal">{column}</Typo.Text></th>)}</tr></thead>
          <tbody>
            {rows.map((row, index) => (
              <tr className="n-trow" data-k={`${k}.row${index}`} key={row[0]}>
                {row.map((cell, column) => column === 0 ? <th key={column} scope="row"><Typo.Text as="div" maxWidth="full" wrap="normal">{cell}</Typo.Text></th>
                  : <td key={column}><Typo.Text as="div" maxWidth="full" wrap="anywhere">{cell}</Typo.Text></td>)}
              </tr>
            ))}
            <tr className="n-trow" data-k={`${k}.skel`}><td colSpan={columns.length}><Skeleton height="row" width="full" /></td></tr>
          </tbody>
        </MarkdownTable>
      </MarkdownContent>
    </Block>
  );
}

export interface WorkStage { status: string; previous: string; latest: string; hidden: number; live: boolean }
/** The work card: title and the eye, then the disclosure at each stage (`ws<i>`), stacked and cross-faded. */
export function WorkCard({ title, stages }: { title: string; stages: readonly WorkStage[] }) {
  return (
    <SurfacePanel elevation="none" radius="lg">
      <Stack gap="sm">
        <Stack align="row" cross="start" gap="sm" justify="between">
          <Typo.Label as="span" minWidth="0" truncate>{title}</Typo.Label>
          <ButtonContainer size="icon-sm"><IconButton label={TURN.progressDetails} opticalAlign="top-end" tabIndex={-1}><Eye size="md" /></IconButton></ButtonContainer>
        </Stack>
        <div className="n-stack">
          {stages.map((stage, index) => (
            <div className={stages.length === 1 ? undefined : index === 0 ? "n-out" : "n-fade"} data-k={`ws${index}`} key={index}>
              <WorkActivityDisclosure detailsId={`work-${index}`} detailsLabel={title} expanded={false} hiddenCount={stage.hidden} label={`${stage.status} · ${stage.latest}`}
                latest={stage.latest} live={stage.live} onToggle={nothing} previous={stage.previous || undefined} status={stage.status}>
                <Fragment />
              </WorkActivityDisclosure>
            </div>
          ))}
        </div>
      </Stack>
    </SurfacePanel>
  );
}
/** Steps from one stage of the card to the next. The first is drawn until the next covers it (marking it fades it out). */
export const stage = (from: number, to: number) => [from === 0 ? show("ws0") : hide(`ws${from}`), show(`ws${to}`)];

/** A turn's foot as the recordings show it: copy, more, how long it worked, when. */
export function Foot({ text, worked, time }: { text: string; worked: string; time: string }) {
  return (
    <MessageFooter>
      <CopyButton copiedLabel={APP.copied} label={APP.copy} text={text} />
      <IconButton label={TURN.more} tabIndex={-1}><MoreHorizontal size="sm" /></IconButton>
      <span>{APP.workedFor(worked)}</span>
      <Typo.Text as="time" numeric="tabular">{time}</Typo.Text>
    </MessageFooter>
  );
}

/** "응답 생성 중 · 0분 N초", one label per second (`${k}.<s>`), stacked. */
export function Ticker({ k, seconds }: { k: string; seconds: number }) {
  return <div className="n-stack">{Array.from({ length: seconds }, (_, second) => <div className="n-fade" data-k={`${k}.${second}`} key={second}><StatusLine label={TURN.working(second)} /></div>)}</div>;
}
/** Advances a ticker from second `from` to `to`, one label a second from now, without moving the clock. */
export function ticking(play: ReturnType<typeof script>, k: string, from: number, to: number) {
  for (let second = from + 1; second <= to; second += 1) play.after((second - from) * 1000, hide(`${k}.${second - 1}`), show(`${k}.${second}`));
  return play;
}
