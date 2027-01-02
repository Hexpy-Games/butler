import { appCopy, useAppLocale } from "@/app/copy";
import { Button, SetupWizardStepAction, Stack, Typo } from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { WizardError, WizardFrame, WizardLoading } from "./WizardFrame";

export function UndoPage() {
  useAppLocale();
  const { undo, cancelUndo, remove } = useImportWizardStore();
  const text = appCopy.settings.agentImport.wizard;
  return <WizardFrame title={text.undoTitle}
    actions={!undo?.pending && <>
      <SetupWizardStepAction onClick={cancelUndo}>{text.cancel}</SetupWizardStepAction>
      {!undo?.failed && <Button size="lg" variant="destructive" onClick={() => void remove()}>{text.remove}</Button>}
    </>}>
    {undo?.pending ? <WizardLoading label={text.removingChats} /> : <Stack gap="sm">
      {undo?.failed && <WizardError message={text.removeFailed} retry={() => void remove()} />}
      <Typo.Body>{text.undoBody}</Typo.Body><Typo.Body>{text.undoKeeps}</Typo.Body>
    </Stack>}
  </WizardFrame>;
}
