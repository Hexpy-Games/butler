import { useState } from "react";
import type { ShowcaseGuidance } from "../../showcase";
import { Button } from "../../components/Button";
import { Card } from "../../components/Card";
import { FileText, ListChecks } from "../../components/Icons";
import { Typo } from "../../components/Typo";
import { MessageCard } from "./MessageCard";

// #region recipe: A plan to decide
function PlanCard() {
  return (
    <MessageCard icon={<ListChecks size="lg" />} title="Tidy the release notes" detail="Four steps, two files" onOpen={() => undefined}
      headerLabel="Open the plan: Tidy the release notes"
      footer={<><Button size="sm" variant="secondary" text="Ask for changes" /><Button size="sm" text="Start" /></>}>
      <Typo.Body>Group the entries by feature, then check every link.</Typo.Body>
    </MessageCard>
  );
}
// #endregion

// #region recipe: A card that unfolds
function ChangedFiles() {
  const [open, setOpen] = useState(true);
  return (
    <MessageCard icon={<FileText size="lg" />} title="3 files changed" expanded={open} onToggle={() => setOpen(!open)} headerLabel="Changed files">
      <Typo.Body>notes.md, links.md, index.md</Typo.Body>
    </MessageCard>
  );
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "A card Butler puts in the conversation: icon, title, one quiet line, then its content on the title's text edge.",
  whenToUse: ["Something in a turn to open, decide or unfold: a plan, a proposal, changed files, a failure"],
  whenNotToUse: [
    { when: "A question from Butler", use: "ComposerQuestionPanel" },
    { when: "An approval", use: "ComposerDecisionPanel" },
    { when: "An item in a grid on a page", use: "Card" },
    { when: "Found items to compare in an answer", use: "ItemCard" },
  ],
  recipes: [
    { name: "A plan to decide", description: "The title line opens the plan; the footer holds the decision, primary last.", render: () => <PlanCard /> },
    { name: "A card that unfolds", description: "onToggle puts a chevron after the title and shows the content below it.", render: () => <ChangedFiles /> },
  ],
  doDont: [
    {
      do: { caption: "One fill, no outline; the content starts on the title's text edge.", render: () => <PlanCard /> },
      dont: { caption: "A card inside a card doubles the edges.", render: () => <MessageCard title="3 files changed"><Card><Typo.Body>notes.md</Typo.Body></Card></MessageCard> },
    },
  ],
  content: [
    "Title: what the card is, in a few words, one line. Detail: one line that adds a fact, never a repeat of the title.",
    "The tone colours the icon only: accent while it needs the person, success when it finished, danger when it failed. The words say it too.",
    "Buttons on the card are secondary or primary, never outline.",
  ],
  accessibility: [
    "A title line that opens or toggles is one button named by headerLabel or the title; a toggle carries aria-expanded.",
    "The icon is decorative; say the state in the title or detail.",
    "actions stay outside that button, so each is its own stop.",
  ],
  tokens: ["--message-card-bg", "--message-card-hover", "--message-card-control", "--message-card-filter", "--message-card-inset", "--message-card-gap", "--message-card-text", "--radius-popover"],
};
