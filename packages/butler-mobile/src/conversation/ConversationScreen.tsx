import { useEffect, useRef, useState } from "react";
import { Platform, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Stack } from "expo-router";
import { useScrollEdgeEffectRef } from "@bsky.app/expo-scroll-edge-effect";
import { LegendList, type LegendListRef } from "@legendapp/list/react-native";
import type { SessionView, StewardChild } from "../../../butler-protocol/src/index.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { Button, ButtonGroup, EdgeFade, IconButton, icons, Spinner, StatusLine, Surface, Text, useHeaderInset, useHeaderOptions, useTokens } from "@/ds";
import { opaque } from "../design/tokens";
import { useAppLocale, useMobileCopy } from "@/i18n";
import { pendingDecision, type PendingDecision } from "./approval";
import { withQuestionAnswers, type ConversationRow } from "./questionAnswers";
import { ApprovalCard, BrowserHandoffCard } from "./ApprovalCard";
import { QuestionAnswerCard, QuestionCard } from "./QuestionCard";
import { SessionInfoSheet } from "./SessionInfoSheet";
import { useSessionView } from "./useSessionView";
import { ChatComposer, type ChatComposerHandle } from "./ChatComposer";
import { ScrollToBottomButton } from "./ScrollToBottomButton";
import { NewChatIntro } from "./NewChatIntro";
import { Message, UserMessage } from "./Message";
import { useSessionQueue } from "./useSessionQueue";
import { queuedConversationItems } from "./queue";
import { QueuedMessageItem } from "./QueuedMessageItem";
import { anchoredStewardChildren } from "./stewardAnchors";
import { latestStatus, turnStatusLabel } from "./workStatus";
import { createSelectableRows } from "./selectableRows";
import { SelectableRowsContext } from "@/ds/internal/textSelection";
import { ImageSessionContext } from "./imageViewer";
import { useElapsed } from "./useElapsed";
import { ActivityTimeline, LiveTurnWork } from "./ActivityHistory";
import { projectActivities } from "./activityProjection";
import { useControls } from "./useControls";
import { usePlanProposals } from "./usePlanProposals";
import { ProposalContext } from "./ProposalCard";

export function ConversationScreen({ id, title, project, group, initialText = "", computerRemoved, sourceMessageId, embedded, onCreated }: {
  id?: string; title: string; project?: string; group?: string; initialText?: string; computerRemoved?: boolean; sourceMessageId?: string;
  embedded?: boolean; onCreated?(chat: { id: string; title: string; text?: string }): void;
}) {
  const copy = useMobileCopy();
  const appCopy = getAppCopy(useAppLocale());
  const t = useTokens();
  const stops = t.gradient("--conversation-bg").stops;
  const options = useHeaderOptions(opaque(stops[0][0]));
  const headerInset = useHeaderInset();
  const composer = useRef<ChatComposerHandle>(null);
  const [infoOpen, setInfoOpen] = useState(false);
  const session = useSessionView(id);
  const { view, error, reload } = session;
  const queue = useSessionQueue(id, view);
  const controls = useControls(id, !id);
  const proposals = usePlanProposals({ view, queue, controls, computerRemoved, reload, onRevise: () => composer.current?.focus() });
  const [text, setText] = useState(initialText);
  const [pending, setPending] = useState<string | null>(null);
  const [dockHeight, setDockHeight] = useState(0);
  const [keyboard, setKeyboard] = useState(0);
  const [atEnd, setAtEnd] = useState(true);
  const [latest, setLatest] = useState("");
  const [unread, setUnread] = useState(false);
  const [jumps, setJumps] = useState(0);
  useEffect(() => { if (atEnd) setUnread(false); }, [atEnd]);
  useEffect(() => { if (!atEnd && latest) setUnread(true); }, [latest]);
  const [sends, setSends] = useState(0);
  const decision = view ? pendingDecision(view) : null;
  const hasDecision = !!decision && (decision.kind !== "question" || decision.request.question_state === "pending");
  const items = queuedConversationItems(queue.view?.queued_messages ?? [], view?.messages ?? []);
  return <Surface variant="conversation" grow edges={["left", "right"]}>
    {embedded ? <PaneHeader title={title} onInfo={id ? () => setInfoOpen(true) : undefined} />
      : <Stack.Screen options={{ ...options, title, headerLargeTitle: false,
      ...(id ? Platform.OS === "ios" ? {
        unstable_headerRightItems: () => [{ type: "button", label: copy.chat.info,
          icon: { type: "sfSymbol", name: "info.circle" }, onPress: () => setInfoOpen(true) }],
      } : { headerRight: () => <IconButton icon={icons.Info} variant="ghost" label={copy.chat.info} onPress={() => setInfoOpen(true)} /> } : {}) }} />}
    {id ? <SessionInfoSheet open={infoOpen} onClose={() => setInfoOpen(false)} id={id} title={title} view={view} /> : null}
    {error ? <View style={{ flex: 1, justifyContent: "center", padding: t.length("--space-4"), gap: t.length("--space-4") }}>
      <Text tone="danger">{copy.chat.loadFailed}</Text>
      <ButtonGroup><Button label={copy.chat.retry} onPress={reload} /></ButtonGroup>
    </View> : !id && pending === null ? <NewChatIntro project={project} title={title} dockHeight={dockHeight}
      setText={setText} onSend={value => { void composer.current?.send(value); }} />
      // The transcript's bottom spacing is the dock's height, so it mounts once the dock has reported it.
      : !dockHeight ? null : <ProposalContext.Provider value={proposals}><ConversationMessages {...session} sourceMessageId={sourceMessageId} headerInset={embedded ? 0 : headerInset} dockHeight={dockHeight} keyboard={keyboard} sends={sends} jumps={jumps} onAtEndChange={setAtEnd} onLatestChange={setLatest}>{anchors => <>
      {pending !== null ? <UserMessage message={{ text: pending }}>
        <Text variant="caption" tone="tertiary">{appCopy.sidebar.newSessionStarting}</Text>
      </UserMessage> : null}
      {items.map(item => <QueuedMessageItem key={item.key} item={item} onEdit={setText} refresh={queue.refresh} />)}
      {view ? <TurnStatus view={view} hasDecision={hasDecision} anchors={anchors} /> : null}
      {view && decision ? <PendingRequest decision={decision} view={view} reload={reload} /> : null}
    </>}</ConversationMessages></ProposalContext.Provider>}
    <ChatComposer ref={composer} id={id} project={project} group={group} view={view} hasDecision={hasDecision} computerRemoved={computerRemoved}
      controls={controls} revisingTitle={proposals.revisingTitle} onCancelRevision={proposals.cancelRevision}
      text={text} setText={setText} onPending={setPending} onCreated={onCreated} refreshQueue={queue.refresh}
      onHeightChange={(height, covered) => { setDockHeight(height); setKeyboard(covered); }}
      onSend={() => setSends(value => value + 1)} backdrop={{ color: opaque(stops[stops.length - 1][0]), visible: !atEnd }}
      accessory={<ScrollToBottomButton visible={!atEnd && latest !== ""} unread={unread}
        onPress={() => { setUnread(false); setJumps(value => value + 1); }} />} />
  </Surface>;
}

function PaneHeader({ title, onInfo }: { title: string; onInfo?(): void }) {
  const t = useTokens();
  const insets = useSafeAreaInsets();
  const copy = useMobileCopy();
  return <View style={{
    paddingTop: insets.top,
    paddingHorizontal: t.length("--space-4"),
    minHeight: insets.top + t.length("--control-hit-target"),
    flexDirection: "row",
    alignItems: "center",
    gap: t.length("--space-2"),
  }}>
    <View style={{ flex: 1 }}><Text variant="panelTitle" lines={1}>{title}</Text></View>
    {onInfo ? <IconButton icon={icons.Info} variant="ghost" label={copy.chat.info} onPress={onInfo} /> : null}
  </View>;
}

type ConversationMessagesProps = {
  view: SessionView | null; reload(): void; loadingEarlier: boolean; loadEarlier(): void; resumeEarlier(): void;
  sourceMessageId?: string; headerInset: number; dockHeight: number; keyboard: number; sends: number; jumps: number; children: (anchors: ReturnType<typeof anchoredStewardChildren>) => React.ReactNode;
  onAtEndChange(atEnd: boolean): void; onLatestChange(latest: string): void;
};

function ConversationMessages({ view, reload, loadingEarlier, loadEarlier, resumeEarlier, sourceMessageId, headerInset, dockHeight, keyboard, sends, jumps, onAtEndChange, onLatestChange, children }: ConversationMessagesProps) {
  const copy = useMobileCopy();
  const t = useTokens();
  const [selection] = useState(() => Platform.OS === "ios" ? createSelectableRows() : null);
  const stops = t.gradient("--conversation-bg").stops;
  const list = useRef<LegendListRef | null>(null);
  const edgeRef = useScrollEdgeEffectRef();
  const [scrolled, setScrolled] = useState(false);
  // iOS adds the keyboard inset natively (automaticallyAdjustKeyboardInsets).
  const inset = dockHeight + (Platform.OS === "android" ? keyboard : 0);
  const anchors = anchoredStewardChildren(view?.messages ?? [], view);
  const rows = withQuestionAnswers(view?.messages ?? [], view?.question_answers ?? [], message => message.role === "user"
    || (message.role === "assistant" && (message.text !== "" || !!message.answer_blocks?.length || anchors.has(message.id)
      || (view?.session_id !== "general" && (!!message.turn_activity_rows?.length || (message.status !== "streaming" && !!message.work_blocks?.length))))));
  const openedSource = useRef<string | undefined>(undefined);
  const sourceIndex = sourceMessageId ? rows.findIndex(row => row.id === sourceMessageId) : -1;
  useEffect(() => {
    if (sourceIndex < 0 || openedSource.current === sourceMessageId) return;
    const frame = requestAnimationFrame(() => {
      openedSource.current = sourceMessageId;
      void list.current?.scrollToIndex({ index: sourceIndex + Number(loadingEarlier), animated: false });
    });
    return () => cancelAnimationFrame(frame);
  }, [sourceMessageId, sourceIndex, loadingEarlier]);
  useLatestRow(rows, onLatestChange);
  useEffect(() => { if (sends || jumps) void list.current?.scrollToEnd({ animated: true }); }, [sends, jumps]);
  // The native keyboard inset does not scroll the list; once the list knows the inset it follows its end.
  useEffect(() => { if (Platform.OS === "ios") list.current?.reportContentInset({ bottom: keyboard }); }, [keyboard]);
  return <>
    <ImageSessionContext.Provider value={view?.session_id}>
    <SelectableRowsContext.Provider value={selection}>
      <LegendList ref={list} refScrollView={edgeRef} data={loadingEarlier ? [EARLIER, ...rows] : rows} keyExtractor={row => row.id} extraData={view}
        renderItem={({ item }: { item: ConversationRow | typeof EARLIER }) => "earlier" in item ? <Spinner label={copy.chat.earlier} /> : "questionAnswer" in item ? <QuestionAnswerCard answer={item.questionAnswer} /> : <Message message={item}
          onReload={reload}
          liveRows={item.role === "assistant" && !!item.turn_id && item.turn_id === view?.active_turn?.id ? view.active_turn.progress?.safe_progress_rows : undefined}
          retryable={item.turn_id === view?.latest_turn?.id && !!view?.latest_turn?.retryable}
          stewardChild={anchors.get(item.id)} sessionId={view?.session_id} projectId={view?.project_id} />}
        initialScrollAtEnd maintainScrollAtEnd maintainVisibleContentPosition
        contentInsetAdjustmentBehavior="never" scrollIndicatorInsets={{ top: headerInset }} automaticallyAdjustKeyboardInsets={Platform.OS === "ios"}
        keyboardDismissMode="interactive" keyboardShouldPersistTaps="handled" scrollEventThrottle={16}
        contentContainerStyle={{ paddingHorizontal: t.length("--space-4"), paddingTop: headerInset + t.length("--space-4"), gap: t.length("--space-4") }}
        onViewableItemsChanged={selection?.onViewableItemsChanged}
        onStartReached={loadEarlier}
        onScroll={({ nativeEvent }) => {
          onAtEndChange(nearEnd(nativeEvent));
          setScrolled(nativeEvent.contentOffset.y > 0);
        }}
        onScrollBeginDrag={() => { selection?.begin(); resumeEarlier(); }}
        onMomentumScrollBegin={() => selection?.begin()}
        onScrollEndDrag={({ nativeEvent }) => { if (!nativeEvent.velocity?.y) selection?.settle(); }}
        onMomentumScrollEnd={() => selection?.settle()}
        // The list leaves no gap after its last row, so the footer keeps the row gap above itself.
        ListFooterComponent={<View style={{ paddingTop: rows.length ? t.length("--space-4") : 0, paddingBottom: inset + t.length("--space-4"), gap: t.length("--space-4") }}>{children(anchors)}</View>}
      />
    </SelectableRowsContext.Provider>
    </ImageSessionContext.Provider>
    <EdgeFade color={opaque(stops[0][0])} edge="top" offset={headerInset} visible={scrolled} />
  </>;
}

function PendingRequest({ decision, view, reload }: { decision: PendingDecision; view: SessionView; reload(): void }) {
  if (decision.kind === "question") return <QuestionCard key={decision.request.request_ref} request={decision.request} sessionId={view.session_id} reload={reload} />;
  if (decision.kind === "handoff") return <BrowserHandoffCard key={decision.card.requestRef} card={decision.card} view={view} reload={reload} />;
  return <ApprovalCard key={decision.card.requestRef} card={decision.card} count={decision.count} sessionId={view.session_id} reload={reload} />;
}

/** The loading row above the oldest message. It is a row so the list holds the reader's place when it comes and goes, as for any row above the screen. */
const EARLIER = { id: "earlier", earlier: true } as const;

type ScrollMetrics = { contentSize: { height: number }; layoutMeasurement: { height: number }; contentOffset: { y: number } };
const nearEnd = ({ contentSize, layoutMeasurement, contentOffset }: ScrollMetrics) =>
  contentSize.height - layoutMeasurement.height - contentOffset.y < 48;

/** Reports the last row's version ("" with no rows or once the list unmounts); it changes when a row is added or the last row grows (desktop latestMessageVersion). */
function useLatestRow(rows: ConversationRow[], report: (latest: string) => void) {
  const last = rows.at(-1);
  const latest = !last ? "" : "questionAnswer" in last ? last.id : `${last.id}:${last.status ?? ""}:${last.text.length}`;
  useEffect(() => { report(latest); return () => report(""); }, [latest, report]);
}

function TurnStatus({ view, hasDecision, anchors }: {
  view: SessionView; hasDecision: boolean; anchors: ReturnType<typeof anchoredStewardChildren>;
}) {
  const copy = useMobileCopy();
  const locale = useAppLocale();
  const turn = view.active_turn;
  const elapsed = useElapsed(turn?.progress?.started_at ?? turn?.created_at);
  if (!turn) {
    const child = [...anchors.values()].at(-1)?.child;
    return child && (child.active_turn || child.waiting_for_children) ? <DelegatedTurnStatus child={child} sessionId={view.session_id} /> : null;
  }
  const waiting = turn.state === "waiting_for_form";
  if (waiting ? hasDecision : !["queued", "accepted", "thinking", "streaming", "waiting_for_tool", "cancelling", "retrying"].includes(turn.state)) return null;
  const attached = view.messages.some(m => m.role === "assistant" && m.turn_id === turn.id);
  const rows = turn.progress?.safe_progress_rows ?? [];
  const work = !waiting && view.session_id !== "general" && !attached ? projectActivities(rows, turn.id, locale) : null;
  return <>
    {work ? work.activities.length ? <ActivityTimeline activities={work.activities} currentState={work.semanticState} live />
      : <LiveTurnWork rows={rows} turnId={turn.id} storeKey={turn.id} /> : null}
    <StatusLine label={waiting ? copy.chat.waitingForYou : turnStatusLabel(turn, locale)}
      elapsed={waiting ? undefined : elapsed} active={!waiting} morphKey={view.session_id} />
  </>;
}

function DelegatedTurnStatus({ child, sessionId }: { child: StewardChild; sessionId: string }) {
  const locale = useAppLocale();
  const elapsed = useElapsed(child.relation.created_at);
  return <StatusLine label={latestStatus(child.active_turn?.progress?.safe_progress_rows ?? [], child.active_turn?.id, true, child.status, locale) ?? child.title} elapsed={elapsed} active morphKey={sessionId} />;
}
