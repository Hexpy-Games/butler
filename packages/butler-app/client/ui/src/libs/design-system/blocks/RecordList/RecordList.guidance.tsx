import type { ShowcaseGuidance } from "../../showcase";
import { Calendar } from "../../components/Icons";
import { RecordList } from "./RecordList";

// #region recipe: Grouped records
function Today() {
  return <RecordList groups={[{ id: "today", title: "Today", hideCount: true, items: [
    { id: "holiday", title: "Public holiday", mark: <Calendar size="sm" /> },
  ] }]} />;
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "Group related records in one panel with status and optional source actions.",
  whenToUse: ["Records that readers scan by group"],
  whenNotToUse: [{ when: "A single number with a trend", use: "MetricCard" }],
  recipes: [{ name: "Grouped records", description: "Add groups in reading order.", render: () => <Today /> }],
  doDont: [],
  content: ["Use a short status beside the title and put details below it."],
  accessibility: ["Give every group a title and every progress meter a label."],
  tokens: ["--line", "--text-secondary", "--text-tertiary"],
};
