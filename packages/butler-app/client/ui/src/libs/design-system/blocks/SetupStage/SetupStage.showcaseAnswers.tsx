import { useState } from "react";
import type { ShowcaseRenderContext } from "../../showcase";
import { Minus, UserRound } from "../../components/Icons";
import { Stack } from "../../components/Stack";
import { SetupAnswer, SetupAnswerGroup, SetupAnswers, SetupStageSheet } from "./index";

const labels = {
  "en-US": {
    one: "Pick one", many: "Pick several", yes: ["Yes", "Get to know me"], no: ["No", "I will not look for things to do"],
    soon: "Coming soon", bold: ["Bold", "Acts first"], areas: ["Work", "Money", "Health", "Home"],
  },
  "ko-KR": {
    one: "하나 고르기", many: "여러 개 고르기", yes: ["네", "알아가 주세요"], no: ["아니요", "먼저 도울 일을 찾지 않습니다"],
    soon: "준비 중입니다", bold: ["공격적", "먼저 움직입니다"], areas: ["업무", "돈", "건강", "집"],
  },
} as const;

/** Radio answers with a disabled one, and checkbox answers. */
export function AnswerSets({ context }: { context: ShowcaseRenderContext }) {
  const copy = labels[context.locale];
  const [one, setOne] = useState<number | null>(null);
  const [many, setMany] = useState<number[]>([0]);
  const toggle = (at: number) => setMany((prior) => (prior.includes(at) ? prior.filter((value) => value !== at) : [...prior, at]));
  return (
    <Stack gap="xl">
      <SetupAnswerGroup id="answers-one" title={copy.one}>
        <SetupAnswers columns={3} labelledBy="answers-one">
          {[copy.yes, copy.no].map(([title, line], at) => (
            <SetupAnswer description={line} icon={at ? <Minus size="md" /> : <UserRound size="md" />} key={title} selected={one === at} title={title} onClick={() => setOne(at)} />
          ))}
          <SetupAnswer description={copy.bold[1]} disabled meta={copy.soon} title={copy.bold[0]} onClick={() => setOne(2)} />
        </SetupAnswers>
      </SetupAnswerGroup>
      <SetupAnswerGroup id="answers-many" title={copy.many}>
        <SetupAnswers columns={2} labelledBy="answers-many" multiple>
          {copy.areas.map((title, at) => <SetupAnswer key={title} multiple selected={many.includes(at)} title={title} onClick={() => toggle(at)} />)}
        </SetupAnswers>
      </SetupAnswerGroup>
      <SetupStageSheet size="field"><SetupAnswers columns={2} dense label={copy.one}>
        {copy.areas.slice(0, 2).map((title, at) => <SetupAnswer key={title} selected={one === at} title={title} onClick={() => setOne(at)} />)}
      </SetupAnswers></SetupStageSheet>
    </Stack>
  );
}
