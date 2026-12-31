import type { ShowcaseGuidance } from "../../showcase";
import { QuotedPassage, QuotedPassageList } from "./QuotedPassage";

// #region recipe: Message quote
function MessageQuote() {
  return <QuotedPassageList>
    <QuotedPassage text="The summary is ready to review." onOpen={() => undefined} openLabel="Go to the original message" />
  </QuotedPassageList>;
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "Show passages quoted from the conversation.",
  whenToUse: ["Above draft text or inside the sent and queued message bubbles."],
  whenNotToUse: [],
  recipes: [{ name: "Message quote", description: "Click the passage to open its source.", render: () => <MessageQuote /> }],
  doDont: [],
  internalExports: { QuotedPassageList: "Stacks quoted passages in reading order." },
  content: ["Use the selected text and preserve its line breaks.", "Use the code font for a passage from a code block."],
  accessibility: ["Use the passage as the source button name and describe the action with openLabel. Label the remove button and leave room for both focus rings."],
  tokens: ["--line-strong", "--text-secondary", "--space-3", "--space-2", "--focus-ring"],
};
