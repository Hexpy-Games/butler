import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStory } from "../../showcase";
import { Button } from "../../components/Button";
import { Calendar, CloudSnow, Notebook, ShieldQuestion } from "../../components/Icons";
import { RecordList, type RecordListGroup } from "./RecordList";

export const meta: ShowcaseMeta = {
  title: "RecordList",
  category: "Conversation & Activity",
  tags: ["groups", "status", "progress"],
  status: "stable",
};

const labels = {
  "en-US": {
    today: "Today", snow: "Snow", weather: "Light snow in the afternoon", holiday: "Public holiday",
    decide: "Decisions", approval: "Approve the draft", review: "Review", work: "Work", epic: "Release preparation",
    long: "Review the release preparation notes and confirm the remaining work with the project team",
    omitted: "2 more",
  },
  "ko-KR": {
    today: "오늘", snow: "눈", weather: "오후에 약한 눈", holiday: "공휴일",
    decide: "결정할 일", approval: "초안 승인", review: "확인하기", work: "작업", epic: "출시 준비",
    long: "출시 준비 기록을 검토하고 프로젝트 팀과 남은 작업 확인", omitted: "외 2개",
  },
};

function groups({ locale }: ShowcaseRenderContext): RecordListGroup[] {
  const text = labels[locale];
  return [
    { id: "today", title: text.today, hideCount: true, items: [
      { id: "weather", title: text.snow, text: text.weather, mark: <CloudSnow size="sm" /> },
      { id: "holiday", title: text.holiday, mark: <Calendar size="sm" /> },
    ] },
    { id: "decide", title: text.decide, items: [
      { id: "approval", title: text.approval, mark: <ShieldQuestion size="sm" />, tone: "warning",
        onOpen: () => {}, action: <Button size="sm" variant="secondary">{text.review}</Button> },
    ] },
    { id: "work", title: text.work, omitted: text.omitted, items: [
      { id: "epic", title: text.epic, mark: <Notebook size="sm" />, state: "2 / 3", progress: { value: 2, max: 3, label: text.epic } },
    ] },
  ];
}

export const stories: ShowcaseStory[] = [
  { name: "Busy", widths: ["375", "app", "wide"], render: context => <RecordList groups={groups(context)} /> },
  { name: "Today only", render: context => <RecordList groups={groups(context).slice(0, 1)} /> },
  { name: "Long titles", widths: ["375", "app"], render: context => {
    const group = groups(context)[1]!;
    return <RecordList groups={[{ ...group, items: [{ ...group.items[0]!, title: labels[context.locale].long }] }]} />;
  } },
  { name: "No group headings", render: context => <RecordList groups={groups(context).map(group => ({ ...group, hideTitle: true }))} /> },
];
