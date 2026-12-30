import { useEffect, useEffectEvent, useState } from "react";
import { View } from "react-native";
import { router, useIsFocused } from "expo-router";
import { HugeiconsIcon } from "@hugeicons/react-native";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import type { ReportBlockView, ReportItemView } from "../../../butler-protocol/src/answer-blocks-view.ts";
import type { SessionPendingAsks } from "../../../butler-protocol/src/pending-asks-contracts.ts";
import { Button, icons, ListGroup, ListGroupItem, ListRow, Meter, Text, useTokens } from "@/ds";
import { GROUP_INNER_GAP, InListGroup } from "../ds/internal/listGroup";
import { useAppLocale } from "@/i18n";
import { useConversation } from "./live";

const marks = {
  weather: icons.Cloud, holiday: icons.Calendar, special_day: icons.Star, place: icons.MapPin, approval: icons.ShieldQuestion,
  question: icons.MessageSquare, proposal: icons.Notebook, session: icons.CheckCircle2, epic: icons.Notebook, automation: icons.Clock3, mail: icons.FileText,
};
const weather = {
  clear: icons.Sun, cloudy: icons.Cloud, fog: icons.CloudFog, rain: icons.CloudRain,
  sleet: icons.CloudSnow, snow: icons.CloudSnow, thunder: icons.CloudLightning,
};
const markColors = {
  neutral: "--text-tertiary", success: "--color-success-text", warning: "--color-warning-text", danger: "--color-danger-text",
} as const;

export function AnswerReport({ report }: { report: ReportBlockView }) {
  const copy = getAppCopy(useAppLocale()).conversation.report;
  const pages = useReportAsks(report);
  const t = useTokens();
  if (!report.groups.length) return null;
  return <View style={{ gap: t.length("--space-3") }}>
    {report.groups.map(group => <ListGroup key={group.key} label={group.key === "today" ? group.title : `${group.title} · ${group.items.length}`}
      footer={group.omitted === undefined ? undefined : copy.more(group.omitted)}>
      {group.items.map(item => <ReportRow key={item.id} item={item} decide={group.key === "decide"}
        page={item.ref?.ask_session_id ? pages[item.ref.ask_session_id] : undefined} />)}
    </ListGroup>)}
  </View>;
}

function useReportAsks(report: ReportBlockView) {
  const { client, subscribe } = useConversation();
  const focused = useIsFocused();
  const isOpen = useEffectEvent(() => focused);
  const [pages, setPages] = useState<Record<string, SessionPendingAsks>>({});
  useEffect(() => {
    setPages({});
    if (!client) return;
    const sessions = new Set(report.groups.filter(group => group.key === "decide")
      .flatMap(group => group.items.flatMap(item => item.ref?.ask_session_id ? [item.ref.ask_session_id] : [])));
    const requests = new Map<string, AbortController>();
    const load = (id: string) => {
      requests.get(id)?.abort();
      const controller = new AbortController();
      requests.set(id, controller);
      void client.request<SessionPendingAsks>(`/sessions/${encodeURIComponent(id)}/pending-asks`, { signal: controller.signal })
        .then(page => {
          if (!controller.signal.aborted && page.session_id === id) setPages(previous => ({ ...previous, [id]: page }));
        }).catch(() => {});
    };
    for (const id of sessions) load(id);
    const unsubscribe = subscribe(event => {
      const id = event.payload?.session_id;
      if (isOpen() && event.type === "pending_asks.changed" && typeof id === "string" && sessions.has(id)) load(id);
    });
    return () => {
      unsubscribe();
      for (const controller of requests.values()) controller.abort();
    };
  }, [client, report, subscribe]);
  return pages;
}

function ReportRow({ item, decide, page }: { item: ReportItemView; decide: boolean; page?: SessionPendingAsks }) {
  const copy = getAppCopy(useAppLocale());
  const t = useTokens();
  const decision = item.kind === "approval" || item.kind === "question" || item.kind === "proposal";
  const tone = item.tone ?? (decision ? "warning" : "neutral");
  const glyph = item.kind === "weather" && item.condition ? weather[item.condition] : marks[item.kind];
  const progress = item.kind === "epic" ? item.progress : undefined;
  const onPress = openItem(item);
  const askId = item.ref?.ask_id;
  const done = page && askId && !page.asks.some(ask => ask.ask_id === askId);
  const kind = item.kind === "approval" ? copy.sessionInfo.approval : item.kind === "proposal" ? copy.canon.epic : copy.sessionInfo.question;
  const age = item.at ? copy.interfaceTemplates.relativeAge(Math.max(0, Math.floor((Date.now() - Date.parse(item.at)) / 1000))) : "";
  const meta = decide && decision ? done ? copy.conversation.report.done : [kind, age].filter(Boolean).join(" · ") : undefined;
  const status = item.state ?? (progress ? `${progress.value} / ${progress.max}` : undefined);
  const action = item.kind === "place"
    ? <Button label={copy.conversation.report.choose} size="sm" variant="secondary" onPress={() => router.push("/settings/general")} />
    : meta && !done && onPress ? <Button label={item.kind === "question" ? copy.conversation.report.answer : copy.conversation.report.review}
      size="sm" variant="secondary" onPress={onPress} /> : null;
  return <>
    <ListRow title={item.title} titleLines={2} meta={progress ? undefined : status} onPress={onPress}
      icon={<HugeiconsIcon icon={glyph} size={t.length("--icon-size-sm")} color={t.color(markColors[tone])} />} />
    {item.text || progress || meta || action ? <InListGroup.Provider value={false}><ListGroupItem>
      {item.text ? <View style={{ marginStart: t.length("--icon-size-lg") + GROUP_INNER_GAP }}>
        <Text variant="caption" tone="secondary">{item.text}</Text>
      </View> : null}
      {progress ? <Meter label={item.title} meta={status ?? ""} value={Math.min(100, progress.value / progress.max * 100)} /> : null}
      {meta ? <Text variant="caption" tone="tertiary">{meta}</Text> : null}
      {action}
    </ListGroupItem></InListGroup.Provider> : null}
  </>;
}

function openItem({ kind, ref }: ReportItemView): (() => void) | undefined {
  if (!ref) return;
  const { session_id: id, message_id: messageId, automation_id: automationId } = ref;
  switch (kind) {
    case "approval": case "question": case "proposal":
      return id && messageId ? () => router.push({ pathname: "/chat/[id]", params: { id, messageId } }) : undefined;
    case "session": case "special_day":
      return id ? () => router.push({ pathname: "/chat/[id]", params: { id, ...(messageId ? { messageId } : {}) } }) : undefined;
    case "automation":
      return automationId ? () => router.push({ pathname: "/automations/[id]", params: { id: automationId } }) : undefined;
  }
}
