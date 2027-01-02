import { useEffect } from "react";
import { appCopy, useAppLocale } from "@/app/copy";
import { Button, Dialog, SettingsField, SettingsSection } from "@/butler-ds";
import { useImportWizardStore, working } from "@/stores/importWizardStore";
import { ImportWizard } from "../imports/wizard/ImportWizard";

export function AgentImportSection() {
  useAppLocale();
  const open = useImportWizardStore(state => state.open);
  const active = useImportWizardStore(working);
  const server = useImportWizardStore(state => state.server);
  const undoPending = useImportWizardStore(state => state.undo?.pending);
  const load = useImportWizardStore(state => state.load);
  const setOpen = useImportWizardStore(state => state.setOpen);
  useEffect(() => {
    void load();
    return () => setOpen(false);
  }, [load, setOpen]);
  const text = appCopy.settings.agentImport.wizard;
  const description = undoPending ? text.removingChats
    : server?.state === "importing" ? text.progress(server.done, server.total) : text.purpose;
  const label = active ? text.showProgress : appCopy.settings.agentImport.run;
  return <Dialog open={open} onOpenChange={setOpen}>
    <SettingsSection id="agent-import" kind="form" title={appCopy.settings.pageSections.agentImport}>
      <SettingsField id="agent-import-open" settingId="agent-import-open" label={text.field} description={description}
        control={<Button id="agent-import-open" size="sm" variant="outline" aria-label={label} onClick={() => setOpen(true)}>
          {label}
        </Button>} />
    </SettingsSection>
    {open && <ImportWizard />}
  </Dialog>;
}
