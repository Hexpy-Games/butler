import type { ReportBlockView, ReportItemView } from "../../../../../../butler-protocol/src/answer-blocks-view";
import { appCopy, useAppLocale } from "@/app/copy";
import { openMessageSource } from "@/app/openMessageSource";
import { useMinuteClock } from "@/app/space/minute-clock";
import { useButlerStore } from "@/app/store";
import { relativeAge } from "@/app/utils";
import {
  Button, Calendar, CheckCircle2, Clock3, Cloud, CloudFog, CloudLightning, CloudRain, CloudSnow, FileText,
  MapPin, MessageSquare, Notebook, RecordList, ShieldQuestion, Star, Sun, Typo,
} from "@/butler-ds";
import { openCanonEpic } from "../canon/canonNavigation";
import { usePendingAsks } from "../session-info/usePendingAsks";
import { openSchedule } from "./InitiatedPanels";

const marks = {
  weather: Cloud, holiday: Calendar, special_day: Star, place: MapPin, approval: ShieldQuestion,
  question: MessageSquare, proposal: Notebook, session: CheckCircle2, epic: Notebook, automation: Clock3, mail: FileText,
};

const weather = { clear: Sun, cloudy: Cloud, fog: CloudFog, rain: CloudRain, sleet: CloudSnow, snow: CloudSnow, thunder: CloudLightning };

export function AnswerReport({ report }: { report: ReportBlockView }) {
  useAppLocale();
  const copy = appCopy.conversation.report;
  if (!report.groups.length) return null;
  return <RecordList groups={report.groups.map(group => ({
    id: group.key, title: group.title, hideCount: group.key === "today",
    omitted: group.omitted === undefined ? undefined : copy.more(group.omitted),
    items: group.items.map(item => {
      const decision = item.kind === "approval" || item.kind === "question" || item.kind === "proposal";
      const Mark = item.kind === "weather" && item.condition ? weather[item.condition] : marks[item.kind];
      const progress = item.kind === "epic" ? item.progress : undefined;
      const onOpen = openItem(item);
      return {
        id: item.id, mark: <Mark size="sm" />, tone: item.tone ?? (decision ? "warning" : "neutral"),
        title: item.title, text: item.text, onOpen,
        state: item.state ?? (progress ? `${progress.value} / ${progress.max}` : undefined),
        progress: progress ? { ...progress, label: item.title } : undefined,
        foot: group.key === "decide" && decision ? <DecisionFoot item={item} onOpen={onOpen} /> : undefined,
        action: item.kind === "place" ? <Button size="sm" variant="secondary" onClick={() => useButlerStore.getState().openSettings("general")}>
          {copy.choose}
        </Button> : undefined,
      };
    }),
  }))} />;
}

function DecisionFoot({ item, onOpen }: { item: ReportItemView; onOpen?: () => void }) {
  const copy = appCopy.conversation.report;
  const page = usePendingAsks(item.ref?.ask_session_id ?? "");
  useMinuteClock(Boolean(item.at));
  const askId = item.ref?.ask_id;
  const done = page && askId && !page.asks.some(ask => ask.ask_id === askId);
  const kind = item.kind === "approval" ? appCopy.sessionInfo.approval : item.kind === "proposal" ? appCopy.canon.epic : appCopy.sessionInfo.question;
  return <>
    <Typo.Caption tone="tertiary">{done ? copy.done : [kind, relativeAge(item.at)].filter(Boolean).join(" · ")}</Typo.Caption>
    {!done && onOpen ? <Button size="sm" variant="secondary" onClick={onOpen}>{item.kind === "question" ? copy.answer : copy.review}</Button> : null}
  </>;
}

function openItem({ kind, ref, title }: ReportItemView): (() => void) | undefined {
  if (!ref) return;
  const { session_id: sessionId, message_id: messageId, project_id: projectId, epic_id: epicId, automation_id: automationId } = ref;
  switch (kind) {
    case "approval": case "question": case "proposal":
      return sessionId && messageId ? () => void openMessageSource({ sessionId, messageId }) : undefined;
    case "session": case "special_day":
      if (!sessionId) return;
      return messageId ? () => void openMessageSource({ sessionId, messageId })
        : () => useButlerStore.getState().openSession(sessionId, title);
    case "epic": return projectId && epicId ? () => openCanonEpic(projectId, epicId) : undefined;
    case "automation": return automationId ? () => openSchedule(automationId) : undefined;
  }
}
