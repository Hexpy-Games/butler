import { appCopy, useAppLocale } from "@/app/copy";
import { Stack, Typo } from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { FinishActions, WizardFrame } from "./WizardFrame";

export function UndonePage() {
  useAppLocale();
  const counts = useImportWizardStore(state => state.undo?.counts);
  const text = appCopy.settings.agentImport.wizard;
  return <WizardFrame title={text.undoneTitle} actions={<FinishActions />}>
    <Stack gap="sm">
      {counts && <Typo.Body>{text.removed(counts.removed)}{counts.kept > 0 && <> {text.kept(counts.kept)}</>}</Typo.Body>}
      <Typo.Body>{text.undoneKeeps}</Typo.Body>
    </Stack>
  </WizardFrame>;
}
