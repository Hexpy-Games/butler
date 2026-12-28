import { useEffect, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { notifyStatus } from "@/app/notifications";
import { useButlerStore } from "@/app/store";
import { Button, IconButton, Mic, Popover, PopoverContent, PopoverTrigger, ProgressMeter, Stack, Typo } from "@/butler-ds";
import { useComposerStore } from "../conversation/composerStore";
import { microphoneAccess, voiceDownload, voiceMegabytes, voiceModelDownloading } from "./voiceApi";
import { refreshVoiceSettings, startVoiceRecording, useVoiceDownloadPolling, useVoiceStore } from "./voiceStore";

export function VoiceButton() {
  useAppLocale();
  const desktop = Boolean(window.butlerApp);
  const settings = useVoiceStore(s => s.settings);
  const recording = useVoiceStore(s => [...s.jobs.values()].some(job => job.phase === "recording"));
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [denied, setDenied] = useState(false);
  const [downloadFailed, setDownloadFailed] = useState(false);
  const model = settings?.models.find(item => item.model_ref === settings.selected);
  const needsDownload = model?.state != null && model.state !== "ready";
  const failed = model?.state === "failed" || downloadFailed;
  const copy = appCopy.conversation.voice;
  const percent = Math.round(100 * (model?.bytes_done ?? 0) / (model?.bytes || 1));

  useEffect(() => {
    if (!desktop) return;
    if (!useVoiceStore.getState().settings) void refreshVoiceSettings().catch(() => undefined);
    const check = () => void microphoneAccess().then(status => setDenied(status === "denied")).catch(() => undefined);
    check();
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, [desktop]);

  useVoiceDownloadPolling(open && needsDownload);
  useEffect(() => {
    if (!needsDownload) setOpen(false);
  }, [needsDownload]);

  async function click() {
    setBusy(true);
    const sessionId = useComposerStore.getState().draftSessionId;
    try {
      const settings = await refreshVoiceSettings();
      if (!settings.enabled || sessionId !== useComposerStore.getState().draftSessionId) return;
      const selected = settings.models.find(item => item.model_ref === settings.selected);
      if (selected?.state != null && selected.state !== "ready") {
        setDownloadFailed(false);
        setOpen(true);
        return;
      }
      const status = await microphoneAccess(true);
      setDenied(status === "denied");
      if (status !== "denied" && sessionId === useComposerStore.getState().draftSessionId) startVoiceRecording(sessionId);
    } catch {
      notifyStatus(copy.failed, { tone: "error" });
    } finally { setBusy(false); }
  }

  async function download(ref: string) {
    setBusy(true);
    try {
      setDownloadFailed(false);
      useVoiceStore.setState({ settings: await voiceDownload(ref, "POST") });
    } catch { setDownloadFailed(true); }
    finally { setBusy(false); }
  }

  if (!desktop || !settings?.enabled) return null;
  return <Popover open={open && needsDownload} onOpenChange={next => { if (!next) setOpen(false); }}>
    <PopoverTrigger asChild>
      <IconButton label={denied ? copy.permission : copy.input} disabled={denied || busy || recording}
        onClick={() => { if (!open) void click(); }}>
        <Mic size="md" />
      </IconButton>
    </PopoverTrigger>
    {model && needsDownload && <PopoverContent align="end" side="top" sideOffset={10} width="narrow" onOpenAutoFocus={e => e.preventDefault()}>
      {voiceModelDownloading(model) ? <ProgressMeter label={copy.downloading(model.display_name)}
        value={percent} meta={`${percent}% · ${voiceMegabytes(model.bytes_done)} / ${copy.size(voiceMegabytes(model.bytes ?? 0))}`} /> :
        <Stack gap="sm">
          <Stack gap="xs">
            <Typo.Body>{copy.input}</Typo.Body>
            <Typo.Caption tone="secondary">{failed ? copy.downloadFailed : copy.localDescription}</Typo.Caption>
          </Stack>
          <Stack align="row" justify="end" gap="sm">
            {!failed && <Button size="sm" variant="ghost" text={copy.chooseModel} onClick={() => {
              setOpen(false);
              void useButlerStore.getState().openSettings("models");
            }} />}
            <Button size="sm" variant="default" disabled={busy} onClick={() => void download(model.model_ref)}
              text={failed ? copy.retry : copy.download(voiceMegabytes(model.bytes ?? 0))} />
          </Stack>
        </Stack>}
    </PopoverContent>}
  </Popover>;
}
