import { useId } from "react";
import type { ShowcaseGuidance } from "../../showcase";
import { Button } from "../../components/Button";
import { Typo } from "../../components/Typo";
import { SetupAnswer, SetupAnswers, SetupStage, SetupStageStep } from "./index";

// #region recipe: One question
function OneQuestion() {
  const titleId = useId();
  return (
    <SetupStage embedded intro="none" part={0} partLabel="Part 1 of 3" stepKey="start" title="How should we start?" tone="light">
      <SetupStageStep title="How should we start?" titleId={titleId} actions={<Button size="lg">Next</Button>}>
        <SetupAnswers columns={2} label="How should we start?">
          <SetupAnswer title="Set up now" selected onClick={() => undefined} />
          <SetupAnswer title="Skip" onClick={() => undefined} />
        </SetupAnswers>
      </SetupStageStep>
    </SetupStage>
  );
}
// #endregion

// #region recipe: Without dots
function WithoutDots() {
  const titleId = useId();
  return (
    <SetupStage embedded intro="none" stepKey="consent" title="Please read this before we start" tone="light">
      <SetupStageStep title="Please read this before we start" titleId={titleId} actions={<Button size="lg">Agree</Button>} />
    </SetupStage>
  );
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "First-run questions on the open backdrop: Butler asks one large question at a time, answered with cards.",
  whenToUse: ["Onboarding where Butler asks one thing per screen", "A setup that ends on the new-chat screen"],
  whenNotToUse: [
    { when: "A setup wizard with a step list and a card", use: "SetupWizardShell" },
    { when: "A settings page", use: "SettingsShell" },
    { when: "Picking a service by its logo", use: "ChoiceCard" },
  ],
  recipes: [
    { name: "One question", description: "embedded renders it inside a page; the app shows it full-window.", render: () => <OneQuestion /> },
    { name: "Without dots", description: "A short pass that is not the first setup leaves out part and partLabel.", render: () => <WithoutDots /> },
  ],
  doDont: [
    {
      do: { caption: "One question with a few answers.", render: () => <OneQuestion /> },
      dont: { caption: "Several questions on one screen read as a form.", render: () => <Typo.Body>Language, safety, model and keys on one page</Typo.Body> },
    },
  ],
  content: [
    "The title is a question; the answers are a few words, with one line of description when they need it.",
    "Give every question its own stepKey; data-test-class and other product selectors are passed in by the product.",
    "landFromSetup(update) leaves the stage for the app; resolve update's promise when the next screen is in place, and handle the promise it returns.",
  ],
  accessibility: [
    "One-pick answers are a radio group with one tab stop; arrow keys move focus only, Enter or Space picks.",
    "Several-pick answers are checkboxes, each a tab stop. A disabled answer stays focusable and its meta says why.",
    "A spoken line is announced when the pick changes, not while its text changes.",
    "Reduced motion swaps questions and lands at once.",
  ],
  tokens: ["--riso-paper", "--typo-new-chat-title-size", "--typo-new-chat-title-size-md", "--typo-setup-title-line-height", "--typo-setup-title-line-height-greeting", "--typo-setup-title-size-sm",
    "--typo-setup-title-line-height-sm", "--typo-h4-size", "--color-surface-raised-opaque",
    "--accent", "--line", "--line-strong", "--radius-panel", "--focus-ring", "--space-lg", "--motion-base", "--motion-fast", "--motion-deliberate",
    "--motion-slow", "--motion-flight", "--motion-stagger-intro", "--motion-ease-standard", "--motion-ease-accelerate", "--motion-ease-decelerate",
    "--motion-ease-emphasized", "--motion-distance-md", "--motion-distance-lg", "--titlebar-height"],
};
