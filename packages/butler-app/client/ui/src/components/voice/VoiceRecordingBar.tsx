import { useEffect, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { Box, Button, ButtonContainer, CheckIcon, ComposerCardToolbarSpacer, ComposerSendButton, IconButton, Presence, Stack, Typo, VoiceLevel, X } from "@/butler-ds";
import { cancelVoiceJob, finishVoiceRecording, retryVoiceJob, useVoiceStore } from "./voiceStore";

export function VoiceRecordingBar({ sessionId }: { sessionId: string }) {
  useAppLocale();
  const job = useVoiceStore(s => s.jobs.get(sessionId));
  const [now, setNow] = useState(Date.now);
  const phase = job?.phase;
  useEffect(() => {
    if (phase !== "recording") return;
    const interval = window.setInterval(() => setNow(Date.now()), 1000);
    return () => {
      window.clearInterval(interval);
      if (useVoiceStore.getState().jobs.get(sessionId)?.phase === "recording") {
        finishVoiceRecording(sessionId);
      }
    };
  }, [phase, sessionId]);
  if (!job) return null;
  const copy = appCopy.conversation.voice;
  const seconds = Math.max(0, Math.floor((now - job.startedAt) / 1000));
  const time = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  const failure = job.errorCode === "voice_key_rejected" ? copy.keyRejected : copy.failed;
  return <Presence present motion="fade">
    <Stack align="row" cross="center" gap="sm" grow minWidth="0">
      {phase === "failed" ? <>
        <Box paddingStart="sm" grow minWidth="0">
          <Typo.Caption tone="danger" truncate><span aria-hidden="true">{failure}</span></Typo.Caption>
        </Box>
        <ButtonContainer size="sm" wrap={false} shrink={false}>
          <Button type="button" size="sm" variant="outline" onClick={() => cancelVoiceJob(sessionId)} text={appCopy.common.cancel} />
          <Button type="button" size="sm" variant="default" onClick={() => retryVoiceJob(sessionId)} text={copy.retry} />
        </ButtonContainer>
      </> : <>
        <IconButton label={appCopy.common.cancel} onClick={() => cancelVoiceJob(sessionId)}><X size="md" /></IconButton>
        {phase === "recording" ? <Stack align="row" cross="center" gap="sm" grow minWidth="0">
          <VoiceLevel levels={job.levels} live />
          <Typo.Caption tone="secondary"><span aria-hidden="true">{time}</span></Typo.Caption>
        </Stack> : <ComposerCardToolbarSpacer />}
        <ComposerSendButton aria-label={copy.done} type="button" busy={phase === "busy"} onClick={() => finishVoiceRecording(sessionId)}>
          <CheckIcon size="md" />
        </ComposerSendButton>
      </>}
    </Stack>
  </Presence>;
}
