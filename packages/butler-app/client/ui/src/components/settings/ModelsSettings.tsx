import { useAppLocale } from "@/app/copy.ts";
import { VoiceModelsSettings } from "./VoiceModelsSettings";
import { VoiceModelManagementPage } from "./VoiceModelManagementPage";
import { VoiceModelAddPage } from "./VoiceModelAddPage";
import { ImageModelsSettings } from "./ImageModelsSettings";
import { useState } from "react";
import { DisclosureRow } from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import { useSettingsUIStore } from "@/stores/settingsUIStore.ts";
import { SettingsPage, SettingsSection } from "./SettingsFormComponents";
import { BackupModelsSummary } from "./BackupModelsSummary";
import { ButlerModelFields } from "./ButlerModelFields";
import { ModelAddEditPage } from "./ModelAddEditPage";
import { ImageModelManagementPage } from "./ImageModelManagementPage";
import { ImageModelAddPage } from "./ImageModelAddPage";
import { useButlerStore } from "@/app/store";
import { registeredModels } from "./modelManagementUtils";
import { deleteRegisteredModel } from "./modelManagementApi";
import { ModelManagementPage } from "./ModelManagementPage";
import { WorkerMaxSimultaneousField, WorkerProfileAddButton } from "./WorkerProfileControls";
import { WorkerProfileEditor } from "./WorkerProfileEditor";
import { modelCredentialSections } from "./ModelCredentialSections";
import { useSavedKeys } from "./hooks/useSavedKeys";
import { useConnectedAccounts } from "./hooks/useConnectedAccounts";
import { useExternalClis } from "./hooks/useExternalClis";
import { useWorkerProfiles } from "./hooks/useWorkerProfiles";

/**
 * The Models page. The main model and backup models are always visible; worker profiles sit in a collapsed Advanced
 * disclosure on the same page.
 */
export function ModelsSettings() {
  useAppLocale();
  const draft = useSettingsUIStore((state) => state.draft);
  const modelRoute = useSettingsUIStore((state) => state.modelRoute);
  const [advancedOpen, setAdvancedOpen] = useState(false);

  if (!draft) return null;

  if (modelRoute.page === "management") return <ChatModelManagementPage />;
  if (modelRoute.page === "imageManagement") return <ImageModelManagementPage />;
  if (modelRoute.page === "imageAdd") return <ImageModelAddPage />;
  if (modelRoute.page === "voiceManagement") return <VoiceModelManagementPage />;
  if (modelRoute.page === "voiceAdd") return <VoiceModelAddPage />;
  if (modelRoute.page === "add") return <ModelAddEditPage />;
  if (modelRoute.page === "edit") {
    return <ModelAddEditPage modelRef={modelRoute.modelRef} />;
  }
  return <ModelsRootPage advancedOpen={advancedOpen} onToggleAdvanced={() => setAdvancedOpen(!advancedOpen)} />;
}

function ChatModelManagementPage() {
  const catalog = useButlerStore(s => s.modelCatalog);
  const setCatalog = useButlerStore(s => s.setModelCatalog);
  const openAdd = useSettingsUIStore(s => s.openModelAdd);
  const openEdit = useSettingsUIStore(s => s.openModelEdit);
  return <ModelManagementPage models={registeredModels(catalog)} onAdd={openAdd} onEdit={openEdit}
    onDelete={async model => { const result = await deleteRegisteredModel(model); setCatalog(result.catalog); }}
    sectionId="registered-models" title={appCopy.settings.modelManagement.title} />;
}

/** Main model controls and the existing Advanced disclosure. */
function ModelsRootPage({ advancedOpen, onToggleAdvanced }: { advancedOpen: boolean; onToggleAdvanced: () => void }) {
  const workers = useWorkerProfiles();
  const savedKeys = useSavedKeys();
  const accounts = useConnectedAccounts();
  const externalClis = useExternalClis();
  const settingsCopy = appCopy.settings;
  const sections = settingsCopy.pageSections;
  return (
    <SettingsPage>
      <SettingsSection id="butler-model" kind="form" title={sections.butlerModel}>
        <ButlerModelFields />
      </SettingsSection>
      <SettingsSection id="backup-models" kind="form" title={sections.backupModels}>
        <BackupModelsSummary />
      </SettingsSection>
      <SettingsSection id="image-models" kind="form" title={sections.imageModels}>
        <ImageModelsSettings />
      </SettingsSection>
      {window.butlerApp && <VoiceModelsSettings />}
      {modelCredentialSections({ savedKeys, accounts, externalClis })}
      <SettingsSection id="advanced-models" kind="form" title={settingsCopy.modelsAdvanced.title}>
        <DisclosureRow
          data-test-class="settings-models-advanced"
          title={settingsCopy.modelsAdvanced.contents}
          reveals
          open={advancedOpen}
          onToggle={onToggleAdvanced}
        />
      </SettingsSection>
      {advancedOpen && (
        <>
          <SettingsSection
            id="worker-profiles"
            kind="list"
            title={sections.workerProfiles}
            description={workers.canAdd ? undefined : settingsCopy.workerProfilesPanel.addLimitReached}
            actions={<WorkerProfileAddButton canAdd={workers.canAdd} onAdd={workers.addProfile} />}
          >
            <WorkerMaxSimultaneousField
              maxSimultaneousWorkers={workers.maxSimultaneousWorkers}
              onMaxChange={workers.setMaxSimultaneousWorkers}
            />
            {workers.profiles.map((profile, index) => (
              <WorkerProfileEditor
                key={profile.id}
                profile={profile}
                models={workers.models}
                onUpdate={(partial) => workers.updateProfile(index, partial)}
                onDelete={() => workers.deleteProfile(profile.id)}
              />
            ))}
          </SettingsSection>
        </>
      )}
    </SettingsPage>
  );
}
