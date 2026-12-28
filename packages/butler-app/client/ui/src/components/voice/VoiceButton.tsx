import { useEffect, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { notifyStatus } from "@/app/notifications";
import { IconButton, Mic, Popover, PopoverTrigger } from "@/butler-ds";
import { useComposerStore } from "../conversation/composerStore";
import { microphoneAccess, voiceDownload } from "./voiceApi";
import { VoiceDownloadPopover } from "./VoiceDownloadPopover";
import { refreshVoiceSettings, startVoiceRecording, useVoiceDownloadPolling, useVoiceStore } from "./voiceStore";

export function VoiceButton() {
  useAppLocale();
  const desktop = Boolean(window.butlerApp);
  const settings = useVoiceStore(s => s.settings);
  const recording = useVoiceStore(s => [...s.jobs.values()].some(job => job.phase === "recording"));
  const open = useVoiceStore(s => s.downloadPopoverOpen);
  const handlingClick = useRef(false);
  const [busy, setBusy] = useState(false);
  const [denied, setDenied] = useState(false);
  const [downloadFailed, setDownloadFailed] = useState(false);
  const model = settings?.models.find(item => item.model_ref === settings.selected);
  const needsDownload = model?.state != null && model.state !== "ready";
  const failed = model?.state === "failed" || downloadFailed;
  const copy = appCopy.conversation.voice;

  useEffect(() => {
    if (!desktop) return;
    if (!useVoiceStore.getState().settings) void refreshVoiceSettings().catch(() => undefined);
    const check = () => void microphoneAccess().then(status => setDenied(status === "denied")).catch(() => undefined);
    check();
    window.addEventListener("focus", check);
    return () => {
      window.removeEventListener("focus", check);
      handlingClick.current = false;
      useVoiceStore.setState({ downloadPopoverOpen: false });
    };
  }, [desktop]);

  useVoiceDownloadPolling(open && needsDownload);
  useEffect(() => {
    if (!needsDownload) useVoiceStore.setState({ downloadPopoverOpen: false });
  }, [needsDownload]);

  async function click() {
    if (busy || handlingClick.current) return;
    handlingClick.current = true;
    const sessionId = useComposerStore.getState().draftSessionId;
    try {
      const settings = await refreshVoiceSettings();
      if (!handlingClick.current || !settings.enabled || sessionId !== useComposerStore.getState().draftSessionId) return;
      const selected = settings.models.find(item => item.model_ref === settings.selected);
      if (selected?.state != null && selected.state !== "ready") {
        setDownloadFailed(false);
        useVoiceStore.setState({ downloadPopoverOpen: true });
        return;
      }
      const status = await microphoneAccess(true);
      setDenied(status === "denied");
      if (handlingClick.current && status !== "denied" && sessionId === useComposerStore.getState().draftSessionId) startVoiceRecording(sessionId);
    } catch {
      notifyStatus(copy.failed, { tone: "error" });
    } finally { handlingClick.current = false; }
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
  return <Popover open={open && needsDownload} onOpenChange={next => { if (!next) useVoiceStore.setState({ downloadPopoverOpen: false }); }}>
    <PopoverTrigger asChild>
      <IconButton label={denied ? copy.permission : copy.input} disabled={denied || recording}
        onClick={() => { if (!open) void click(); }}>
        <Mic size="md" />
      </IconButton>
    </PopoverTrigger>
    {model && needsDownload && <VoiceDownloadPopover model={model} failed={failed} busy={busy} download={download} />}
  </Popover>;
}
