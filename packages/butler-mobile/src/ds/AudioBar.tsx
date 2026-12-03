import { View } from "react-native";
import { useTokens } from "../design/useTokens";
import { IconButton } from "./Button";
import { icons } from "./icons";
import { Meter } from "./Meter";

export interface AudioBarProps {
  playing: boolean;
  elapsed: string;
  total: string;
  progress: number;
  onPlayPause: () => void;
  onBack: () => void;
  onForward: () => void;
  playLabel: string;
  pauseLabel: string;
  backLabel: string;
  forwardLabel: string;
}

export function AudioBar({
  playing, elapsed, total, progress, onPlayPause, onBack, onForward, playLabel, pauseLabel, backLabel, forwardLabel,
}: AudioBarProps) {
  const gap = useTokens().length("--space-4");
  return <View style={{ gap }}>
    <Meter label={elapsed} meta={total} value={progress} />
    <View style={{ flexDirection: "row", alignItems: "center", justifyContent: "center", gap }}>
      <IconButton icon={icons.SkipBack} label={backLabel} onPress={onBack} />
      <IconButton icon={playing ? icons.Pause : icons.Play} label={playing ? pauseLabel : playLabel}
        onPress={onPlayPause} size="control" variant="secondary" />
      <IconButton icon={icons.SkipForward} label={forwardLabel} onPress={onForward} />
    </View>
  </View>;
}
