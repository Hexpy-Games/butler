import type { ShowcaseGuidance } from "../../showcase";
import { VoiceLevel } from "./VoiceLevel";

// #region recipe: Voice levels during recording
function Recording() {
  return <VoiceLevel levels={[0.2, 0.4, 0.8, 0.6, 0.2]} />;
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "Show microphone levels as 2px bars with 2px gaps at any width. Quiet levels are dots. Louder levels are taller and darker.",
  whenToUse: ["Show that voice input is picking up sound."],
  whenNotToUse: [{ when: "A task is progressing toward completion.", use: "ProgressMeter" }],
  recipes: [
    { name: "Voice levels during recording", description: "For live scrolling, append levels from 0 to 1 to the same array at VOICE_LEVELS_PER_SECOND. Reduced motion steps.", render: () => <Recording /> },
  ],
  doDont: [],
  content: ["Keep text labels outside the level meter."],
  accessibility: ["The bars are decorative. Announce the recording state separately."],
  tokens: ["--text-primary"],
};
