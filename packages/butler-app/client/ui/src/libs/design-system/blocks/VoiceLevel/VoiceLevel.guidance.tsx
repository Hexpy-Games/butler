import type { ShowcaseGuidance } from "../../showcase";
import { VoiceLevel } from "./VoiceLevel";

// #region recipe: Voice levels during recording
function Recording() {
  return <VoiceLevel levels={[0.2, 0.4, 0.8, 0.6, 0.2]} />;
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "Show recent microphone levels in a recording toolbar.",
  whenToUse: ["Show that voice input is picking up sound."],
  whenNotToUse: [{ when: "A task is progressing toward completion.", use: "ProgressMeter" }],
  recipes: [
    { name: "Voice levels during recording", description: "Pass levels from 0 to 1, newest last.", render: () => <Recording /> },
  ],
  doDont: [],
  content: ["Keep text labels outside the level meter."],
  accessibility: ["The bars are decorative. Announce the recording state separately."],
  tokens: ["--text-secondary", "--radius-pill", "--motion-fast", "--motion-ease-standard"],
};
