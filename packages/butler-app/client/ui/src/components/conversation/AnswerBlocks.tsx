import { ChatEpicCards } from "../canon/ChatEpicCards";
import { memo, useMemo } from "react";
import type { AnswerBlockSet } from "../../../../../../butler-protocol/src/app-contracts";
import type { AnswerBlockView, AnswerBlocksView } from "../../../../../../butler-protocol/src/answer-blocks-view";
import { parseAnswerBlocks } from "../../../../../../butler-protocol/src/answer-blocks-parse";
import { answerMetricTrend } from "../../../../../../butler-protocol/src/answer-metric-trend";
import { Button, Popup, Inline, KeyValueRow, MetricCard, MetricGrid, Notice, PillButton, Presence, usePresence, Reply, ItemCardSkeleton, Skeleton, Stack } from "@/butler-ds";
import { useAppLocale } from "@/app/copy";
import { showLatestMessages } from "@/app/messageNavigation";
import { useButlerStore } from "@/app/store";
import { receiptEpicIds, type ReplyProposal } from "@/app/canonProposals";
import { useAnswerDrafts, draftBlocks } from "@/app/answerDrafts";
import { openConversationLink } from "../browser/browserBridge";
import { AnswerItem } from "./AnswerItem";
import { AnswerReport } from "./AnswerReport";
import { AnswerCards } from "./AnswerCards";
import { AnswerChart, AnswerGallery, AnswerSourceLine, AnswerTable } from "./AnswerDataBlocks";
import { AnswerSessionContext, ReplyTurnContext, runAnswerAction, useAnswerSession } from "./answerBlockActions";
import { AnswerLeafBlocks } from "./AnswerLeafBlocks";
import { AnswerBlockFrame, AnswerBlockOriginContext, type AnswerBlockOrigin } from "./AnswerBlockFrame";
import { AnswerContainers } from "./AnswerContainers";
import { substitutedModel } from "./hooks/composerSubmitControls";

const Block = memo(function Block({ block, path, streaming, incoming }: { block: AnswerBlockView; path: string; streaming?: boolean; incoming?: unknown[] }) {
  const sendMessage = useButlerStore(state => state.sendMessage);
  const sessionId = useAnswerSession();
  switch (block.type) {
    case "report": return <AnswerReport report={block} />;
    case "epics": return <ChatEpicCards projectId={block.project_id} ids={block.ids} render={cards =>
      <AnswerBlockFrame block={block} path={path}>{cards}{streaming ? <Skeleton height="row" width="full" /> : null}</AnswerBlockFrame>} />;
    case "columns": case "tabs": case "group": return <AnswerContainers block={block} render={(leaf, suffix) => <AnswerBlockFrame block={leaf} path={`${path}${suffix}`} child><Block block={leaf} path={`${path}${suffix}`} /></AnswerBlockFrame>} />;
    case "timeline": case "checklist": case "progress": case "text": case "image": case "quote": return <AnswerLeafBlocks block={block} />;
    case "cards": return <AnswerCards block={block} streaming={streaming} incoming={incoming} />;
    case "table": return <AnswerTable block={block} streaming={streaming} incoming={incoming} />;
    case "gallery": return <AnswerGallery block={block} incoming={incoming} />;
    case "facts": return <Stack gap="xs">{block.items.map((item, index) =>
      <AnswerItem key={index} superseded={incoming !== undefined && !incoming.includes(item)}><KeyValueRow label={item.label} value={item.value} description={<AnswerSourceLine item={item} />} /></AnswerItem>)}</Stack>;
    case "metrics": return <MetricGrid>{block.items.map((item, index) => <AnswerItem key={index} superseded={incoming !== undefined && !incoming.includes(item)}><Stack gap="xs">
      <MetricCard label={item.label} value={[item.value, item.unit].filter(value => value !== undefined).join(" ")}
        change={item.delta} trend={answerMetricTrend(item.delta, item.direction)} />
      <AnswerSourceLine item={item} />
    </Stack></AnswerItem>)}</MetricGrid>;
    case "chart": return <AnswerChart block={block} />;
    case "callout": return <Notice tone={block.tone ?? "neutral"} message={block.text} />;
    case "actions": return <Inline>{block.items.map((item, index) => <AnswerItem key={index} superseded={incoming !== undefined && !incoming.includes(item)}>{"ask" in item
      ? <PillButton surface="glass" icon={<Reply size="sm" />} onClick={() => runAnswerAction(() => {
        showLatestMessages();
        return sendMessage(item.ask, substitutedModel());
      })}>{item.ask}</PillButton>
      : <Button variant="secondary" iconStart={<Popup size="sm" />} onClick={() => runAnswerAction(() => openConversationLink(item.open, sessionId))}>{item.label}</Button>}</AnswerItem>)}</Inline>;
  }
});

/** Domain records are parsed once per changed block snapshot; all presentation belongs to DS blocks. */
export const AnswerBlocks = memo(function AnswerBlocks({ sets, sessionId, turnId, messageId, replyText, saved, preview, proposals, quoteSource }: { quoteSource?: string; proposals?: readonly ReplyProposal[]; sets?: (Omit<AnswerBlockSet, "spec"> & { spec: AnswerBlocksView })[]; sessionId?: string; turnId?: string; messageId?: string; replyText?: string; saved?: boolean; preview?: boolean }) {
  const parsed = useMemo(() => sets?.flatMap(set => {
    const spec = parseAnswerBlocks(set?.spec);
    return spec ? spec.blocks : [];
  }) ?? [], [sets]);
  const owned = useMemo(() => new Set(receiptEpicIds(proposals ?? [])), [proposals]);
  useAppLocale();
  const reducedMotion = useButlerStore(state => state.settings.reduce_motion);
  const draft = useAnswerDrafts(state => turnId ? state.answerDrafts[turnId] : undefined);
  const final = parsed.length > 0;
  const origin = useMemo<AnswerBlockOrigin>(() => ({ session: sessionId, message: messageId, reply: replyText, saved, preview: preview || !messageId || !final }), [sessionId, messageId, replyText, saved, preview, final]);
  const present = final || draft?.present === true;
  const presence = usePresence(present);
  const entries = useMemo(() => draft ? draftBlocks(draft) : [], [draft]);
  const rendered = final ? parsed : entries.map(entry => entry.view ?? entry.raw);
  if (!rendered.length) return null;
  // A draft is not stored yet, so its icons are asked for again with the turn once the reply is final.
  return <ReplyTurnContext.Provider value={final ? turnId : undefined}><AnswerBlockOriginContext.Provider value={origin}><AnswerSessionContext.Provider value={sessionId}><Presence present={present} motion="fade"><div ref={presence.ref} data-test-class="answer-blocks" data-quote-source={final ? quoteSource : undefined} data-motion={reducedMotion ? "reduced" : undefined}><Stack gap="md">
    {rendered.map((raw, index) => {
      const block = raw as AnswerBlockView;
      const entry = final ? undefined : entries[index];
      const ready = final || Boolean(entry?.view);
      const streaming = entry?.open === true;
      const incoming = entry?.incoming;
      const key = ("id" in block ? block.id : undefined) ?? `${index}:${block.type}`;
      if (ready && block.type === "report") return <Block key={key} block={block} path={`/blocks/${index}`} />;
      if (ready && block.type === "epics") {
        const ids = block.ids.filter(id => !owned.has(id));
        return ids.length ? <Block key={key} block={ids.length < block.ids.length ? { ...block, ids } : block} path={`/blocks/${index}`} streaming={streaming} /> : null;
      }
      return <AnswerBlockFrame key={key} block={block} path={`/blocks/${index}`}>
        {ready ? <Block block={block} path={`/blocks/${index}`} streaming={streaming} incoming={incoming} /> : block.type === "cards" ? <ItemCardSkeleton media={block.media} /> : <Skeleton height="row" width="full" />}
        {streaming && ready && block.type !== "cards" && block.type !== "table" ? <Skeleton height="row" width="full" /> : null}
      </AnswerBlockFrame>;
    })}
  </Stack></div></Presence></AnswerSessionContext.Provider></AnswerBlockOriginContext.Provider></ReplyTurnContext.Provider>;
});
