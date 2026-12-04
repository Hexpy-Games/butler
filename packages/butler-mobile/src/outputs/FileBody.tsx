import { useEffect, useState } from "react";
import { Platform, View } from "react-native";
import { useEvent, useEventListener } from "expo";
import type { File } from "expo-file-system";
import { useIsFocused } from "expo-router";
import { useVideoPlayer, VideoView } from "expo-video";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { AudioBar, Button, ButtonGroup, showToast, Text, useHeaderInset } from "@/ds";
import { useAppLocale, useMobileCopy } from "@/i18n";
import { shareLocalFile } from "./fileAccess";
import { fileMime } from "./fileTypes";
import { mediaProgress, mediaTime, skipTarget } from "./playback";
import type { ResultTarget } from "./results";
import { useViewerFile } from "./useViewerFile";
import { ViewerFailed, ViewerLoading, ViewerState } from "./ViewerStates";

export function FileBody({ target, mode, onFile }: {
  target: Extract<ResultTarget, { kind: "file" }>;
  mode: "media" | "archive" | "external";
  onFile: (file: File) => void;
}) {
  const app = getAppCopy(useAppLocale()), M = useMobileCopy();
  const { state, retry, open } = useViewerFile(target, mode === "external", onFile);
  const [unplayable, setUnplayable] = useState(false);
  if (state.status === "loading") return <ViewerLoading />;
  if (state.status === "failed") return <ViewerFailed message={M.outputs.loadFailed} onRetry={retry} />;
  const { file, canOpen } = state;
  const { title, name, mime } = target;
  if (mode === "media" && !unplayable) {
    const onError = () => setUnplayable(true);
    return fileMime(name, mime).startsWith("audio/")
      ? <AudioPlayer uri={file.uri} onError={onError} />
      : <MediaPlayer uri={file.uri} onError={onError} />;
  }
  const showOpen = canOpen && !(mode === "archive" && Platform.OS === "ios");
  if (mode !== "external") return <OpenElsewhere target={target} file={file} showOpen={showOpen} open={open} />;
  return <ViewerState>
    {!showOpen ? <Text tone="secondary">{M.outputs.unsupported}</Text> : null}
    <ButtonGroup layout="stack">
      {showOpen ? <Button label={app.artifacts.open} onPress={() => {
        void open(file).catch(() => showToast({ message: app.artifacts.openInAppFailed, tone: "error" }));
      }} /> : null}
      <Button variant="secondary" label={M.outputs.share} onPress={() => {
        void shareLocalFile(file, title, fileMime(name, mime)).catch(() => showToast({ message: M.outputs.shareFailed, tone: "error" }));
      }} />
    </ButtonGroup>
  </ViewerState>;
}

function OpenElsewhere({ target, file, showOpen, open }: {
  target: Extract<ResultTarget, { kind: "file" }>;
  file: File;
  showOpen: boolean;
  open: (file: File) => Promise<void>;
}) {
  const app = getAppCopy(useAppLocale()), M = useMobileCopy();
  const { title, name, mime } = target;
  return <ViewerState>
    <Text tone="secondary">{M.outputs.unsupported}</Text>
    <ButtonGroup layout="stack">
      <Button variant="secondary" label={M.outputs.openElsewhere} onPress={() => {
        if (showOpen) {
          void open(file).catch(() => showToast({ message: app.artifacts.openInAppFailed, tone: "error" }));
        } else {
          void shareLocalFile(file, title, fileMime(name, mime)).catch(() => showToast({ message: M.outputs.shareFailed, tone: "error" }));
        }
      }} />
    </ButtonGroup>
  </ViewerState>;
}

function AudioPlayer({ uri, onError }: { uri: string; onError: () => void }) {
  const M = useMobileCopy();
  const player = useVideoPlayer({ uri }, p => {
    p.staysActiveInBackground = false;
    p.timeUpdateEventInterval = 0.5;
  });
  const focused = useIsFocused();
  const { isPlaying } = useEvent(player, "playingChange", { isPlaying: player.playing });
  const [position, setPosition] = useState(0);
  const [duration, setDuration] = useState(player.duration);
  useEffect(() => { if (!focused) player.pause(); }, [focused, player]);
  useEffect(() => { if (player.status === "error") onError(); }, [player]);
  useEventListener(player, "statusChange", ({ status }) => { if (status === "error") onError(); });
  useEventListener(player, "timeUpdate", ({ currentTime }) => setPosition(currentTime));
  useEventListener(player, "sourceLoad", ({ duration }) => setDuration(duration));

  const skip = (delta: number) => {
    const next = skipTarget(player.currentTime, delta, player.duration);
    player.currentTime = next;
    setPosition(next);
  };
  return <ViewerState>
    <AudioBar playing={isPlaying} elapsed={mediaTime(position)} total={mediaTime(duration)} progress={mediaProgress(position, duration)}
      onPlayPause={() => isPlaying ? player.pause() : player.play()} onBack={() => skip(-10)} onForward={() => skip(10)}
      playLabel={M.outputs.play} pauseLabel={M.outputs.pause} backLabel={M.outputs.back10} forwardLabel={M.outputs.forward10} />
  </ViewerState>;
}

function MediaPlayer({ uri, onError }: { uri: string; onError: () => void }) {
  const headerInset = useHeaderInset();
  const insets = useSafeAreaInsets();
  const player = useVideoPlayer({ uri }, p => { p.staysActiveInBackground = false; });
  const focused = useIsFocused();
  useEffect(() => { if (!focused) player.pause(); }, [focused, player]);
  useEffect(() => { if (player.status === "error") onError(); }, [player]);
  useEventListener(player, "statusChange", ({ status }) => { if (status === "error") onError(); });
  return <View style={{ flex: 1, paddingTop: headerInset, paddingBottom: insets.bottom }}>
    <VideoView player={player} nativeControls allowsPictureInPicture={false} style={{
      flex: 1,
      // The DS has no media-background token; the letterbox is black in both themes.
      backgroundColor: "black",
    }} />
  </View>;
}
