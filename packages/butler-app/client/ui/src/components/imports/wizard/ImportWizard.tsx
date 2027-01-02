import { appCopy, useAppLocale } from "@/app/copy";
import { isSettingsWindow } from "@/app/settingsWindow";
import { ADAPTIVE_MEDIA, DialogContent, useMediaMatch } from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { ChatsPage } from "./ChatsPage";
import { ItemsPage } from "./ItemsPage";
import { MemoryPage } from "./MemoryPage";
import { ReviewPage } from "./ReviewPage";
import { RunPage } from "./RunPage";
import { ToolsPage } from "./ToolsPage";
import { UndoPage } from "./UndoPage";
import { UndonePage } from "./UndonePage";
import { WIZARD_DESCRIPTION_ID } from "./WizardFrame";

export function ImportWizard() {
  useAppLocale();
  const view = useImportWizardStore(state => state.view);
  const compact = useMediaMatch(ADAPTIVE_MEDIA.compact);
  let page;
  switch (view) {
    case "tools": page = <ToolsPage />; break;
    case "items": page = <ItemsPage />; break;
    case "chats": page = <ChatsPage />; break;
    case "memory": page = <MemoryPage />; break;
    case "review": page = <ReviewPage />; break;
    case "run": page = <RunPage />; break;
    case "undo": page = <UndoPage />; break;
    case "undone": page = <UndonePage />; break;
  }
  return <DialogContent size="lg" layout="scroll-body" height="full"
    maxHeight={compact || isSettingsWindow() ? "full" : "3/5"}
    onOpenAutoFocus={event => {
      event.preventDefault();
      (event.currentTarget as HTMLElement).querySelector<HTMLElement>('[data-slot="dialog-title"]')?.focus({ preventScroll: true });
    }}
    closeLabel={appCopy.settings.agentImport.wizard.close} aria-describedby={WIZARD_DESCRIPTION_ID} data-import-wizard-view={view}>
    {page}
  </DialogContent>;
}
