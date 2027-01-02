import { useEffect, useState } from "react";
import { appCopy, appLocaleFromLanguage, getAppCopy } from "@/app/copy.ts";
import { acknowledgeChatGptNotice } from "@/app/setupSignIn";
import { useButlerStore } from "@/app/store.ts";
import { ManageChatGptUsage } from "../chatgpt/ChatGptPlanUsage";
import { NativeSelect, NativeSelectOption, SetupFacts, SetupWizardStepAction, Stack, Tooltip, Typo } from "@/butler-ds";
import { SUPPORTED_UI_LANGUAGES, type FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { FirstRunFinishing } from "./FirstRunConnect";
import { FirstRunStepCard } from "./FirstRunStepCard";
import { firstBriefing } from "./firstBriefing";
import type { FirstRunFlow } from "./useFirstRunFlow";
import { useLandingRead } from "./useLandingRead";

/** Finish: what was decided, the reply language, then Start (completion is written there). */
export function FirstRunReady({ flow }: { flow: FirstRunFlow }) {
  const { copy, commit, finish, stored } = flow;
  const [showPlanNotice, setShowPlanNotice] = useState(flow.chatgpt.account?.plan_notice_pending === true);
  useEffect(() => { if (flow.chatgpt.account?.plan_notice_pending) setShowPlanNotice(true); }, [flow.chatgpt.account?.plan_notice_pending]);
  useEffect(() => { if (showPlanNotice && commit.connected) void acknowledgeChatGptNotice("plan").then(flow.chatgpt.setAccount).catch(() => {}); }, [showPlanNotice, Boolean(commit.connected)]);
  const facts = useReadyFacts(flow);
  useLandingRead(flow.mode === "first-run" && Boolean(commit.connected), flow.language);
  if (!commit.connected) return <FirstRunFinishing flow={flow} />;
  const speech = getAppCopy(appLocaleFromLanguage(flow.language)).settings.personaPresetSpeech;
  // The first run speaks in the stored tone; run setup again and renewal keep the plain words, with the name.
  const preset = flow.mode === "first-run" ? stored.view?.persona_preset?.id : undefined;
  const title = (speech[preset ?? "butler"] ?? speech.butler)!.done(flow.names.address);
  return (
    <FirstRunStepCard flow={flow} size="greeting" title={title} onBack={flow.backFromReady}
      actions={<>
        {stored.failed && !finish.reply ? <SetupWizardStepAction onClick={stored.reload}>{copy.retry}</SetupWizardStepAction> : null}
        <SetupWizardStepAction forward disabled={finish.saving || !finish.reply} onClick={finish.complete}>{copy.readyStart}</SetupWizardStepAction>
      </>}
    >
      {finish.failed ? <Typo.Caption role="alert" tone="danger">{copy.finishFailed}</Typo.Caption> : null}
      <SetupFacts facts={facts} />
      {showPlanNotice ? <Stack align="row" cross="center" gap="sm" wrap><Typo.Caption>{appCopy.firstRun.planNotice}</Typo.Caption><ManageChatGptUsage /></Stack> : null}
    </FirstRunStepCard>
  );
}

/** An address is one word: it keeps one line, and the tooltip holds all of it. */
function AccountLine({ account }: { account: string }) {
  return (
    <Tooltip label={account} wrap>
      <Stack as="span" gap="none" minWidth="0" tabIndex={0} aria-label={account}>
        <Typo.Text truncate>{account}</Typo.Text>
      </Stack>
    </Tooltip>
  );
}

/** Rows only for what happened or was chosen. */
function useReadyFacts(flow: FirstRunFlow) {
  const { copy, commit, finish, style, imported } = flow;
  const times = useButlerStore((state) => state.settings.briefing_times);
  const briefing = useButlerStore((state) => state.settings.briefing_enabled);
  const cardId = commit.connected?.cardId;
  if (!cardId) return [];
  const text = { ...copy.import, ...copy.summary };
  const name = copy.providerNames[cardId];
  const account = cardId === "chatgpt" ? flow.signIn.account : cardId === "chatgptCodex" ? flow.codexSignIn.account : undefined;
  const { saved } = style.tone;
  const city = style.place.saved;
  const agents = flow.mode === "first-run" && imported.agents && imported.agents.instructions + imported.agents.servers > 0 ? imported.agents : null;
  const first = city && briefing !== false && times.length ? firstBriefing(times, appLocaleFromLanguage(flow.language)) : null;
  return [
    { label: text.rowAi, value: account ? <>{name}<AccountLine account={account} /></> : name },
    { label: copy.replyRow, value: (
      <NativeSelect aria-label={copy.replyRow} id="first-run-reply-language" size="sm" value={finish.reply ?? flow.language}
        onChange={(event) => finish.setReply(event.target.value as FirstRunLanguage)}>
        {SUPPORTED_UI_LANGUAGES.map(({ value, label }) => <NativeSelectOption key={value} value={value}>{label}</NativeSelectOption>)}
      </NativeSelect>
    ) },
    ...(saved ? [{ label: copy.toneRow, value: `${saved.me || copy.product}\n${style.tone.nameOf(saved.tone)}` }] : []),
    ...(first && city ? [{ label: copy.briefingRow, value: copy.briefingValue(first.day, first.time, city.name) }] : []),
    ...(agents ? [{ label: text.rowAgents, value: text.agentCounts(agents.instructions, agents.servers) }] : []),
  ];
}
