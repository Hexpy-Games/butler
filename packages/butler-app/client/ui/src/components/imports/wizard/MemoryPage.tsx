import { appCopy, useAppLocale } from "@/app/copy";
import { notifyStatus } from "@/app/notifications";
import { Button, ButtonContainer, Stack, Textarea, Typo } from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { useProfileMigrationPrompt } from "../../settings/useProfileMigrationPrompt";
import { StepActions, WizardError, WizardFrame, WizardLoading } from "./WizardFrame";

export function MemoryPage() {
  const language = useAppLocale();
  const { prompt, state, retry } = useProfileMigrationPrompt(language);
  const memoryText = useImportWizardStore(wizard => wizard.memoryText);
  const writeMemory = useImportWizardStore(wizard => wizard.writeMemory);
  const text = appCopy.settings.agentImport.wizard;
  return <WizardFrame title={text.memory} actions={<StepActions disabledReason={memoryText.trim() ? undefined : text.pasteFirst} />}>
    {state === "loading" && <WizardLoading />}
    {state === "failed" && <WizardError message={text.requestFailed} retry={retry} />}
    {state === "ready" && <>
      <Stack gap="sm">
        <Typo.SectionTitle>{text.memorySend}</Typo.SectionTitle>
        <Textarea readOnly rows={4} aria-label={text.request} value={prompt} />
        <ButtonContainer size="sm" justify="end">
          <Button size="sm" variant="outline" onClick={async () => {
            try {
              await navigator.clipboard.writeText(prompt);
              notifyStatus(text.copied, { tone: "ok" });
            } catch {
              notifyStatus(appCopy.conversation.messageActions.copyFailed, { tone: "error" });
            }
          }}>{text.copy}</Button>
        </ButtonContainer>
      </Stack>
      <Stack gap="sm">
        <Typo.SectionTitle>{text.memoryPaste}</Typo.SectionTitle>
        <Textarea rows={5} aria-label={text.answer} placeholder={text.answerHint} value={memoryText}
          onChange={event => writeMemory(event.target.value)} />
      </Stack>
    </>}
  </WizardFrame>;
}
