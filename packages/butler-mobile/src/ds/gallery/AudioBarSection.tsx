import { View } from "react-native";
import { useTokens } from "../../design/useTokens";
import { AudioBar } from "../AudioBar";
import { Text } from "../Text";

const noop = () => {};
const examples = [
  { name: "paused · start", playing: false, elapsed: "0:00", total: "3:15", progress: 0 },
  { name: "playing · middle", playing: true, elapsed: "1:37", total: "3:15", progress: 50 },
  { name: "long", playing: false, elapsed: "1:02:03", total: "2:00:00", progress: 52 },
];

export function AudioBarSection() {
  const t = useTokens();
  return (
    <View style={{ paddingHorizontal: t.length("--adaptive-page-gutter"), gap: t.length("--space-4") }}>
      {examples.map(({ name, ...example }) => (
        <View key={name} style={{ gap: t.length("--space-2") }}>
          <Text variant="caption" tone="tertiary">{name}</Text>
          <AudioBar {...example} playLabel="Play" pauseLabel="Pause" backLabel="10s back" forwardLabel="10s forward"
            onPlayPause={noop} onBack={noop} onForward={noop} />
        </View>
      ))}
    </View>
  );
}
