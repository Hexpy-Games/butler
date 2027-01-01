import { useEffect } from "react";
import { create } from "zustand";
import { apiErrorCode } from "@/app/api";
import { readCachedComposerDraft, writeCachedComposerDraft } from "@/app/composerDraftCache";
import { appCopy } from "@/app/copy";
import { notifyStatus } from "@/app/notifications";
import { useComposerStore } from "../conversation/composerStore";
import { type VoiceSettings, transcribeVoice, voiceModelDownloading, voiceSettings } from "./voiceApi";
import { recordVoice } from "./voiceRecorder";

interface VoiceJob {
  phase: "recording" | "busy" | "failed";
  startedAt: number;
  /** Appended to in place while recording; the meter reads it every frame. */
  levels: number[];
  wav?: Uint8Array;
  errorCode?: string;
}

export const useVoiceStore = create<{
  settings: VoiceSettings | null;
  jobs: ReadonlyMap<string, VoiceJob>;
  downloadPopoverOpen: boolean;
}>()(() => ({ settings: null, jobs: new Map(), downloadPopoverOpen: false }));

/** Settings hold this window; nothing in it could stop a recording. */
let held = false;
let settingsRead: Promise<VoiceSettings> | undefined;
let recording: { sessionId: string; recorder: ReturnType<typeof recordVoice> } | undefined;
const requests = new Map<string, AbortController>();

export function refreshVoiceSettings() {
  if (settingsRead) return settingsRead;
  const previous = useVoiceStore.getState().settings;
  settingsRead = voiceSettings().then(settings => {
    const current = useVoiceStore.getState().settings;
    if (current && current !== previous) return current;
    useVoiceStore.setState({ settings });
    return settings;
  }).finally(() => { settingsRead = undefined; });
  return settingsRead;
}

export function useVoiceDownloadPolling(visible: boolean) {
  const running = useVoiceStore(s => s.settings?.models.some(voiceModelDownloading));
  useEffect(() => {
    if (!visible || !running) return;
    const interval = window.setInterval(() => void refreshVoiceSettings().catch(() => undefined), 800);
    return () => window.clearInterval(interval);
  }, [running, visible]);
}

function setJob(sessionId: string, job?: VoiceJob) {
  useVoiceStore.setState(state => {
    const jobs = new Map(state.jobs);
    if (job) jobs.set(sessionId, job);
    else jobs.delete(sessionId);
    return { jobs };
  });
}

export function startVoiceRecording(sessionId: string) {
  if (held || recording || useVoiceStore.getState().jobs.has(sessionId)) return;
  const levels: number[] = [];
  const recorder = recordVoice(level => { levels.push(level); }, () => finishVoiceRecording(sessionId));
  recording = { sessionId, recorder };
  setJob(sessionId, { phase: "recording", startedAt: Date.now(), levels });
  void recorder.ready.catch(error => {
    if (recording?.recorder !== recorder) return;
    cancelVoiceJob(sessionId);
    const copy = appCopy.conversation.voice;
    const copyKey = error instanceof DOMException ? error.name : "";
    notifyStatus(copyKey === "NotFoundError" ? copy.noDevice : copyKey === "NotAllowedError" ? copy.permission : copy.failed, { tone: "error" });
  });
}

export function finishVoiceRecording(sessionId: string) {
  if (recording?.sessionId !== sessionId) return;
  const { recorder } = recording;
  recording = undefined;
  const job = useVoiceStore.getState().jobs.get(sessionId);
  const wav = recorder.stop();
  if (job) void runTranscription(sessionId, { ...job, wav });
}

/** The settings window holds this one: its recording ends as it does when settings open as a page, and voice settings may have changed there. */
export function settingsHoldVoice(next: boolean) {
  held = next;
  if (held) { if (recording) finishVoiceRecording(recording.sessionId); }
  else void refreshVoiceSettings().catch(() => undefined);
}

export function cancelVoiceJob(sessionId: string) {
  if (recording?.sessionId === sessionId) {
    recording.recorder.cancel();
    recording = undefined;
  }
  requests.get(sessionId)?.abort();
  requests.delete(sessionId);
  setJob(sessionId);
}

export function retryVoiceJob(sessionId: string) {
  const job = useVoiceStore.getState().jobs.get(sessionId);
  if (job?.phase === "failed" && job.wav) void runTranscription(sessionId, job);
}

async function runTranscription(sessionId: string, job: VoiceJob) {
  if (!job.wav) return;
  const controller = new AbortController();
  requests.set(sessionId, controller);
  setJob(sessionId, { ...job, phase: "busy", errorCode: undefined });
  try {
    const { text } = await transcribeVoice(job.wav, controller.signal);
    if (controller.signal.aborted) return;
    if (text.trim()) await appendTranscription(sessionId, text.trim(), controller.signal);
    else notifyStatus(appCopy.conversation.voice.empty);
    if (!controller.signal.aborted) setJob(sessionId);
  } catch (error) {
    if (controller.signal.aborted) return;
    const errorCode = apiErrorCode(error);
    setJob(sessionId, { ...job, phase: "failed", errorCode });
    const composer = useComposerStore.getState();
    if (composer.draftSessionId !== sessionId || !composer.appendDraftText) {
      const copy = appCopy.conversation.voice;
      notifyStatus(errorCode === "voice_key_rejected" ? copy.keyRejected : copy.failed, { tone: "error" });
    }
  } finally {
    if (requests.get(sessionId) === controller) requests.delete(sessionId);
  }
}

async function appendTranscription(sessionId: string, text: string, signal: AbortSignal) {
  const draft = useComposerStore.getState().draftSessionId === sessionId ? null : await readCachedComposerDraft(sessionId);
  if (signal.aborted) return;
  const composer = useComposerStore.getState();
  const active = composer.draftSessionId === sessionId;
  const current = active ? composer.text : draft?.text ?? "";
  const suffix = (current && !/\s$/u.test(current) ? " " : "") + text;
  if (active && composer.appendDraftText) {
    composer.appendDraftText(suffix);
    return;
  }
  const content = active ? composer.contentParts : draft?.content_parts;
  const parts = content && { ...content, parts: [...content.parts, { type: "text" as const, text: suffix }] };
  if (active) {
    if (parts) composer.setContentParts(parts);
    else composer.setText(current + suffix);
  } else if (!writeCachedComposerDraft(sessionId, current + suffix, parts, draft?.element_attachments, draft?.quotes)) {
    throw new Error("voice_draft_write_failed");
  }
}

useComposerStore.subscribe((current, previous) => {
  if (current.draftSessionId === previous.draftSessionId) return;
  useVoiceStore.setState({ downloadPopoverOpen: false });
});
