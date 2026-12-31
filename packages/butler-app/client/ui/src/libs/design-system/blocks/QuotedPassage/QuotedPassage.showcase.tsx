import type { ShowcaseMeta, ShowcaseStory } from "../../showcase";
import { QuotedPassage, QuotedPassageList } from "./QuotedPassage";

export const meta: ShowcaseMeta = {
  title: "QuotedPassage",
  category: "Documents & Artifacts",
  tags: ["quote", "message", "source"],
  status: "beta",
};

const copy = {
  "en-US": { text: "The summary is ready to review.", open: "Go to the original message", remove: "Remove quote" },
  "ko-KR": { text: "요약을 검토할 수 있습니다.", open: "원래 메시지로 이동", remove: "인용 빼기" },
};

export const stories: ShowcaseStory[] = [{
  name: "Passages in a draft",
  states: ["hover", "focus-visible"],
  widths: ["375", "app"],
  render: ({ locale }) => <QuotedPassageList>
    <QuotedPassage text={copy[locale].text} onOpen={() => undefined} openLabel={copy[locale].open}
      onRemove={() => undefined} removeLabel={copy[locale].remove} />
    <QuotedPassage text={"total = subtotal + tax\nreturn total"} code onOpen={() => undefined} openLabel={copy[locale].open} />
  </QuotedPassageList>,
}];
