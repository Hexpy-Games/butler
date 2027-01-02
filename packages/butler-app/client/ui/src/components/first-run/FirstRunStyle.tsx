import {
  Input,
  Minus,
  SetupAnswer,
  SetupAnswerGroup,
  SetupAnswers,
  SetupStageSheet,
  SetupWizardStepAction,
  UserRound,
} from "@/butler-ds";
import { FirstRunStepCard } from "./FirstRunStepCard";
import type { FirstRunFlow } from "./useFirstRunFlow";

const TITLE_ID = "first-run-step-title";

/** Profile building, the fork, and Butler's name and tone. */
export function FirstRunStyle({ flow, screen }: { flow: FirstRunFlow; screen: "learn" | "fork" | "tone" }) {
  if (screen === "learn") return <Learn flow={flow} />;
  if (screen === "fork") return <Fork flow={flow} />;
  return <Tone flow={flow} />;
}

function Learn({ flow }: { flow: FirstRunFlow }) {
  const { copy, style: { learn } } = flow;
  return (
    <FirstRunStepCard flow={flow} title={copy.learnTitle} description={copy.learnBody} onBack={flow.backFromLearn}>
      <SetupAnswers columns={2} labelledBy={TITLE_ID}>
        <SetupAnswer icon={<UserRound size="md" />} title={copy.learnYes} selected={learn.answer === true} onClick={() => learn.pick(true)} />
        <SetupAnswer icon={<Minus size="md" />} title={copy.learnNo} selected={learn.answer === false} onClick={() => learn.pick(false)} />
      </SetupAnswers>
    </FirstRunStepCard>
  );
}

function Fork({ flow }: { flow: FirstRunFlow }) {
  const { copy, style } = flow;
  return (
    <FirstRunStepCard flow={flow} title={copy.forkTitle(flow.names.address)} onBack={flow.backFromFork}>
      <SetupAnswers columns={2} labelledBy={TITLE_ID}>
        <SetupAnswer title={copy.forkSetUp.title} description={copy.forkSetUp.description} selected={style.fork === "setUp"}
          onClick={() => style.pickFork("setUp")} />
        <SetupAnswer title={copy.forkSkip.title} description={copy.forkSkip.description} selected={style.fork === "skip"}
          onClick={() => style.pickFork("skip")} />
      </SetupAnswers>
    </FirstRunStepCard>
  );
}

/** Butler's name and tone, chosen by reading the same moment said each way. */
function Tone({ flow }: { flow: FirstRunFlow }) {
  const { copy, stored, style: { tone } } = flow;
  return (
    <FirstRunStepCard flow={flow} title={copy.toneTitle} onBack={flow.backFromTone} spoken={tone.lines} spokenAt={tone.at}
      actions={<>
        {stored.failed && !tone.ready ? <SetupWizardStepAction onClick={stored.reload}>{copy.retry}</SetupWizardStepAction> : null}
        <SetupWizardStepAction forward disabled={!tone.ready} onClick={tone.submit}>{copy.next}</SetupWizardStepAction>
      </>}>
      <SetupAnswerGroup title={copy.botLabel} id="first-run-me">
        <SetupStageSheet size="field">
          <Input aria-labelledby="first-run-me" autoComplete="off" maxLength={20} placeholder={copy.product} value={tone.me}
            onChange={(event) => tone.setMe(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) tone.submit(); }} />
        </SetupStageSheet>
      </SetupAnswerGroup>
      <SetupAnswerGroup title={copy.toneLabel} id="first-run-tone">
        <SetupAnswers columns={3} dense labelledBy="first-run-tone">
          {tone.cards.map(({ id, name }) => <SetupAnswer data-tone={id} key={id} title={name} selected={tone.selected === id} onClick={() => tone.select(id)} />)}
        </SetupAnswers>
      </SetupAnswerGroup>
    </FirstRunStepCard>
  );
}
