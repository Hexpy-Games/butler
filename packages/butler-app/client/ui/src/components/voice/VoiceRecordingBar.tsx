import { useEffect, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { Button, CheckIcon, ComposerCardToolbarSpacer, ComposerSendButton, IconButton, Presence, Stack, Typo, VoiceLevel, X } from "@/butler-ds";
import { voiceModelName } from "./voiceApi";
import { cancelVoiceJob, finishVoiceRecording, retryVoiceJob, useVoiceStore } from "./voiceStore";

export function VoiceRecordingBar({ sessionId }: { sessionId: string }) {
  useAppLocale();
  const job = useVoiceStore(s => s.jobs.get(sessionId));
  const settings = useVoiceStore(s => s.settings);
  const [now, setNow] = useState(Date.now);
  const bar = useRef<HTMLDivElement>(null);
  const phase = job?.phase;
  useEffect(() => {
    if (phase !== "recording") return;
    const element = bar.current;
    const interval = window.setInterval(() => setNow(Date.now()), 1000);
    return () => {
      window.clearInterval(interval);
      if (element && !element.isConnected && useVoiceStore.getState().jobs.get(sessionId)?.phase === "recording") {
        finishVoiceRecording(sessionId);
      }
    };
  }, [phase, sessionId]);
  if (!job) return null;
  const copy = appCopy.conversation.voice;
  const model = settings?.models.find(item => item.model_ref === settings.selected);
  const seconds = Math.max(0, Math.floor((now - job.startedAt) / 1000));
  const time = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  const failure = job.errorCode === "voice_key_rejected" ? copy.keyRejected : copy.failed;
  return <Presence present motion="fade">
    <Stack {...{ ref: bar }} align="row" cross="center" gap="sm" grow minWidth="0">
      <IconButton label={appCopy.common.cancel} onClick={() => cancelVoiceJob(sessionId)}><X size="md" /></IconButton>
      {phase === "recording" ? <Stack align="row" cross="center" gap="sm" grow minWidth="0">
        <VoiceLevel levels={job.levels} />
        <Typo.Caption tone="secondary"><span aria-hidden="true">{time}</span>
          {model?.state === null ? ` · ${copy.sentTo(voiceModelName(model))}` : null}
        </Typo.Caption>
      </Stack> : <ComposerCardToolbarSpacer />}
      {phase === "failed" ? <>
        <Typo.Caption tone="secondary"><span aria-hidden="true">{failure}</span></Typo.Caption>
        <Button type="button" size="sm" variant="default" onClick={() => retryVoiceJob(sessionId)} text={copy.retry} />
      </> : <ComposerSendButton aria-label={copy.done} type="button" busy={phase === "busy"} onClick={() => finishVoiceRecording(sessionId)}>
        <CheckIcon size="md" />
      </ComposerSendButton>}
    </Stack>
  </Presence>;
}
