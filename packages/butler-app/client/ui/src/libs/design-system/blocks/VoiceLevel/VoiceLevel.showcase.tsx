import type { ShowcaseMeta, ShowcaseStory } from "../../showcase";
import { VoiceLevel } from "./VoiceLevel";

export const meta: ShowcaseMeta = {
  title: "VoiceLevel",
  category: "Composer",
  tags: ["voice"],
  status: "stable",
};

export const stories: ShowcaseStory[] = [
  { name: "Recording", render: () => <VoiceLevel levels={Array.from({ length: 160 }, (_, i) =>
    Math.abs(Math.sin(i * 0.55) * Math.sin(i * 0.17 + 0.6)) * Math.min(1, i / 8))} /> },
  { name: "Quiet", render: () => <VoiceLevel levels={[]} /> },
];
