import { useId, useState } from "react";
import { flushSync } from "react-dom";
import type { ShowcaseRenderContext } from "../../showcase";
import { Button } from "../../components/Button";
import { Field, FieldLabel } from "../../components/Field";
import { FileText, Sparkles } from "../../components/Icons";
import { Input } from "../../components/Input";
import { Typo } from "../../components/Typo";
import { SetupAnswer, SetupAnswers, SetupFacts, SetupStage, SetupStageLine, SetupStageStep } from "./index";

const labels = {
  "en-US": {
    part: "Part of setup", hello: "Hello, I'm Butler", name: "Your name", called: "What to call you (optional)", start: "Start",
    ask: "How should I find our past chats?", on: ["Use the memory model", "Finds chats with a similar meaning"],
    off: ["Do not use it", "Finds chats by their words"], back: "Back", tone: "How should I sound?",
    calm: "Calm butler", cat: "Talking cat", calmLine: "Your dentist appointment is at 10 tomorrow.", catLine: "Dentist at 10 tomorrow, nya!",
    next: "Next", done: "You're all set", ai: "AI", reply: "Reply language", english: "English", again: "Start over",
  },
  "ko-KR": {
    part: "설정 단계", hello: "안녕하세요, 버틀러입니다", name: "이름", called: "호칭 (선택)", start: "시작하기",
    ask: "지난 대화를 어떻게 찾을까요?", on: ["기억 모델 사용", "뜻이 비슷한 대화를 찾습니다"],
    off: ["사용 안 함", "낱말로 대화를 찾습니다"], back: "이전", tone: "어떤 말투로 말할까요?",
    calm: "차분한 집사", cat: "말하는 고양이", calmLine: "내일 10시 치과 예약입니다.", catLine: "내일 10시 치과 예약이다냐!",
    next: "다음", done: "준비를 마쳤습니다", ai: "AI", reply: "답변 언어", english: "한국어", again: "처음부터",
  },
} as const;

type StepName = "hello" | "memory" | "tone" | "done";

/** A short run through the stage: greeting, one pick, a spoken tone, the last screen. */
export function StageFlow({ context, tone, dots = true }: { context: ShowcaseRenderContext; tone: "light" | "dark"; dots?: boolean }) {
  const copy = labels[context.locale];
  const titleId = useId();
  const [step, setStep] = useState<StepName>("hello");
  const [memory, setMemory] = useState<number | null>(null);
  const [voice, setVoice] = useState(0);
  const title = { hello: copy.hello, memory: copy.ask, tone: copy.tone, done: copy.done }[step];
  const back = (to: StepName) => ({ backLabel: copy.back, onBack: () => setStep(to) });
  const parts = dots ? { part: step === "done" ? 2 : step === "tone" ? 1 : 0, partLabel: copy.part } : {};
  return (
    <SetupStage {...parts} embedded intro="none" stepKey={step} title={title} tone={tone}>
      {step === "hello" ? (
        <SetupStageStep size="greeting" title={title} titleId={titleId}>
          <SetupStageLine>
            <Field><FieldLabel htmlFor="stage-name">{copy.name}</FieldLabel><Input id="stage-name" /></Field>
            <Field><FieldLabel htmlFor="stage-called">{copy.called}</FieldLabel><Input id="stage-called" /></Field>
            <Button size="lg" onClick={() => setStep("memory")}>{copy.start}</Button>
          </SetupStageLine>
        </SetupStageStep>
      ) : step === "memory" ? (
        <SetupStageStep {...back("hello")} title={title} titleId={titleId}>
          <SetupAnswers columns={2} label={title}>
            {[copy.on, copy.off].map(([name, line], at) => (
              <SetupAnswer description={line} icon={at ? <FileText size="md" /> : <Sparkles size="md" />} key={name} selected={memory === at} title={name}
                // The pick renders first, so the leaving copy shows it and lingers on it.
                onClick={() => { flushSync(() => setMemory(at)); setStep("tone"); }} />
            ))}
          </SetupAnswers>
        </SetupStageStep>
      ) : step === "tone" ? (
        <SetupStageStep {...back("memory")} actions={<Button size="lg" onClick={() => setStep("done")}>{copy.next}</Button>}
          spoken={[copy.calmLine, copy.catLine]} spokenAt={voice} title={title} titleId={titleId}>
          <SetupAnswers columns={3} dense label={title}>
            {[copy.calm, copy.cat].map((name, at) => <SetupAnswer key={name} selected={voice === at} title={name} onClick={() => setVoice(at)} />)}
          </SetupAnswers>
        </SetupStageStep>
      ) : (
        <SetupStageStep {...back("tone")} size="greeting" title={title} titleId={titleId}
          actions={<Button size="lg" onClick={() => setStep("hello")}>{copy.again}</Button>}>
          <SetupFacts facts={[{ label: copy.ai, value: <Typo.Text>ChatGPT</Typo.Text> }, { label: copy.reply, value: copy.english }]} />
        </SetupStageStep>
      )}
    </SetupStage>
  );
}
