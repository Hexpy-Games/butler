import type { ShowcaseMeta, ShowcaseStory } from "../../showcase";
import { AnswerSets } from "./SetupStage.showcaseAnswers";
import { StageFlow } from "./SetupStage.showcaseParts";

export const meta: ShowcaseMeta = {
  title: "SetupStage",
  category: "Shell",
  tags: ["setup", "first-run", "onboarding", "question", "answers"],
  status: "beta",
};

export const stories: ShowcaseStory[] = [
  { name: "SetupStage (light backdrop)", widths: ["375", "app", "wide"], render: (context) => <StageFlow context={context} tone="light" /> },
  { name: "SetupStage (dark backdrop)", widths: ["375", "app", "wide"], render: (context) => <StageFlow context={context} tone="dark" /> },
  { name: "SetupStage (without dots)", widths: ["375", "app"], render: (context) => <StageFlow context={context} dots={false} tone="light" /> },
  { name: "SetupAnswers (one, several, disabled, dense)", widths: ["375", "app"], render: (context) => <AnswerSets context={context} /> },
];
