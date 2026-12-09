import { appCopy } from "@/app/copy.ts";
import type { SavedCredentialView } from "@/app/types";
import { Button } from "@/butler-ds";
import { ComputerAddDialog } from "./ComputerAddDialog";
import { ComputerAiDialog } from "./ComputerAiDialog";
import { ComputerDeleteDialog } from "./ComputerDeleteDialog";
import { ComputerRow } from "./ComputerRow";
import { ComputerAddFlow } from "./ComputerAddFlow";
import { SettingsSection } from "./SettingsFormComponents";
import type { ComputersSectionState } from "./hooks/useComputersSection";

export function computersSection({ section, savedKeys }: {
  section: ComputersSectionState;
  savedKeys: SavedCredentialView[];
}) {
  const copy = appCopy.computers;
  const { computers, setupFor } = section;
  return (
    <SettingsSection
      id="computers" kind="list" title={copy.listTitle} description={copy.description}
      state={computers.state === "ready" && !computers.computers.length ? "empty" : computers.state}
      emptyMessage={copy.empty} onRetry={() => void computers.refresh()}
      actions={<>
        <Button size="sm" variant="outline" onClick={() => section.setAdding(true)}>{copy.add}</Button>
        {(section.adding || setupFor) && <ComputerAddFlow key={setupFor?.id ?? "add"} computer={setupFor}
          mainModel={computers.mainModel} onClose={section.setupClosed} />}
        <ComputerAddDialog open={section.editing !== null} editing={section.editing}
          onOpenChange={(open) => { if (!open) section.setEditing(null); }} onAdded={section.added}
          mainModel={computers.mainModel} savedKeys={savedKeys} />
        <ComputerAiDialog key={section.aiFor?.id ?? "none"} computer={section.aiFor} savedKeys={savedKeys} onClose={section.aiClosed} />
        <ComputerDeleteDialog computer={section.removing?.computer ?? null}
          unreachable={section.removing?.unreachable ?? false} forget={section.removing?.forget ?? false}
          onForgetChange={(forget) => section.setRemoving((current) => current && { ...current, forget })}
          onCancel={() => section.setRemoving(null)} onConfirm={section.confirmRemove} />
      </>}
    >
      {computers.computers.map((computer) => (
        <ComputerRow key={computer.id} computer={computer} status={computers.statusOf(computer)} busy={computers.busy}
          onSetup={() => section.openSetup(computer)} onEdit={() => section.setEditing(computer)} onRemove={() => section.setRemoving({ computer, forget: false, unreachable: false })} />
      ))}
    </SettingsSection>
  );
}
