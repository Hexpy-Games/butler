import { useState } from "react";
import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStateMatrix, ShowcaseStory } from "../../showcase";
import { Button } from "../../components/Button";
import { IconButton } from "../../components/IconButton";
import { AlertCircle, CheckCircle2, FileText, ListChecks, MoreHorizontal } from "../../components/Icons";
import { Stack } from "../../components/Stack";
import { Typo } from "../../components/Typo";
import { DocumentTile } from "../DocumentTile";
import { MessageCard } from "./MessageCard";

export const meta: ShowcaseMeta = {
  title: "MessageCard",
  category: "Conversation & Activity",
  tags: ["message", "card", "conversation", "plan", "proposal", "result"],
  status: "beta",
};

type Locale = ShowcaseRenderContext["locale"];

const copy = {
  "en-US": {
    plan: "Tidy the release notes", steps: "Four steps, two files", body: "Group the entries by feature, then check every link.",
    revise: "Ask for changes", start: "Start", files: "2 files changed", more: "More", done: "Release notes tidied", doneDetail: "Finished in 4 minutes",
    failed: "The link check stopped", failedDetail: "The page did not answer", retry: "Try again", markdown: "Markdown", bare: "Next up",
  },
  "ko-KR": {
    plan: "릴리스 노트 정리", steps: "4단계, 파일 2개", body: "항목을 기능별로 묶고 링크를 모두 확인합니다.",
    revise: "수정 요청", start: "시작", files: "파일 2개 변경", more: "더 보기", done: "릴리스 노트 정리 완료", doneDetail: "4분 걸림",
    failed: "링크 확인이 멈춤", failedDetail: "페이지가 응답하지 않음", retry: "다시 시도", markdown: "마크다운", bare: "다음 할 일",
  },
} as const;

function Files({ locale }: { locale: Locale }) {
  const [open, setOpen] = useState(true);
  const text = copy[locale];
  return (
    <MessageCard icon={<FileText size="lg" />} title={text.files} content="rows" expanded={open} onToggle={() => setOpen(!open)} headerLabel={text.files}>
      <Stack gap="none">
        {["release-notes.md", "links.md"].map((name) => <DocumentTile key={name} surface="row" title={name} meta={text.markdown} onOpen={() => undefined} />)}
      </Stack>
    </MessageCard>
  );
}

function Plan({ locale }: { locale: Locale }) {
  const text = copy[locale];
  return (
    <MessageCard icon={<ListChecks size="lg" />} title={text.plan} detail={text.steps} onOpen={() => undefined} headerLabel={text.plan}
      footer={<><Button size="sm" variant="secondary" text={text.revise} /><Button size="sm" text={text.start} /></>}>
      <Typo.Body>{text.body}</Typo.Body>
    </MessageCard>
  );
}

export const stories: ShowcaseStory[] = [
  { name: "To decide", widths: ["375", "app", "wide"], render: ({ locale }) => <Plan locale={locale} /> },
  { name: "Unfolds to rows", widths: ["375", "app"], render: ({ locale }) => <Files locale={locale} /> },
  {
    name: "Tones, actions, no icon",
    widths: ["375", "app"],
    render: ({ locale }) => {
      const text = copy[locale];
      return (
        <Stack gap="md">
          <MessageCard icon={<CheckCircle2 size="lg" />} tone="success" title={text.done} detail={text.doneDetail}
            actions={<IconButton label={text.more}><MoreHorizontal size="md" /></IconButton>} />
          <MessageCard icon={<AlertCircle size="lg" />} tone="danger" title={text.failed} detail={text.failedDetail}
            footer={<Button size="sm" variant="secondary" text={text.retry} />} />
          <MessageCard title={text.bare}><Typo.Body>{text.body}</Typo.Body></MessageCard>
        </Stack>
      );
    },
  },
];

export const stateMatrix: ShowcaseStateMatrix = {
  states: ["default", "hover", "focus-visible"],
  render: ({ locale }) => <Plan locale={locale} />,
};
