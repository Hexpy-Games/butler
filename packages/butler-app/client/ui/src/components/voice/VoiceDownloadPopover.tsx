import { appCopy } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { Button, PopoverContent, ProgressMeter, Stack, Typo } from "@/butler-ds";
import { type VoiceModel, voiceDownloadProgress, voiceMegabytes, voiceModelDownloading } from "./voiceApi";
import { useVoiceStore } from "./voiceStore";

export function VoiceDownloadPopover({ model, failed, busy, download }: {
  model: VoiceModel;
  failed: boolean;
  busy: boolean;
  download: (ref: string) => Promise<void>;
}) {
  const copy = appCopy.conversation.voice;
  return <PopoverContent align="end" side="top" sideOffset={10} width="narrow" onOpenAutoFocus={e => e.preventDefault()}>
    {voiceModelDownloading(model) ? <ProgressMeter label={copy.downloading(model.display_name)}
      {...voiceDownloadProgress(model)} /> :
      <Stack gap="sm">
        <Stack gap="xs">
          <Typo.Body>{copy.input}</Typo.Body>
          <Typo.Caption tone="secondary">{failed ? copy.downloadFailed : copy.localDescription}</Typo.Caption>
        </Stack>
        <Stack align="row" justify="end" gap="sm">
          {!failed && <Button size="sm" variant="ghost" text={copy.chooseModel} onClick={() => {
            useVoiceStore.setState({ downloadPopoverOpen: false });
            void useButlerStore.getState().openSettings("models");
          }} />}
          <Button size="sm" variant="default" disabled={busy} onClick={() => void download(model.model_ref)}
            text={failed ? copy.retry : copy.download(voiceMegabytes(model.bytes ?? 0))} />
        </Stack>
      </Stack>}
  </PopoverContent>;
}
