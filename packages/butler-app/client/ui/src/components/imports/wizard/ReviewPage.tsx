import { appCopy, useAppLocale } from "@/app/copy";
import { ListRow, Sparkles, Stack, Typo } from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { AgentGlyph } from "../../first-run/AgentGlyph";
import { SessionImportNewProjects } from "../../settings/SessionImportPicker";
import { allItems } from "../agentItems";
import { wizardSelection } from "../wizardSteps";
import { StepActions, WizardFrame } from "./WizardFrame";

export function ReviewPage() {
  useAppLocale();
  const state = useImportWizardStore();
  const memoryEnabled = useSettingsUIStore(settings => Boolean(settings.personalization?.profiling.enabled));
  const selection = wizardSelection(state, memoryEnabled);
  const { wizard: text, sessions, found, run } = appCopy.settings.agentImport;
  return <WizardFrame title={text.reviewTitle}
    description={!selection.any ? text.nothingPicked : selection.chats.length ? text.reviewBody : text.reviewBodyNoChats}
    actions={<StepActions label={run} disabledReason={selection.any ? undefined : text.nothingPicked} onNext={state.start} />}>
    <Stack gap="sm">
      {selection.tools.map(tool => {
        const choice = selection.settings.find(part => part.source.key === tool.key)?.choice;
        const available = allItems(tool);
        const instructions = Boolean(choice?.instructions && available.instructions);
        const servers = choice?.servers.filter(name => available.servers.includes(name)).length ?? 0;
        const chats = selection.chatSource?.key === tool.key ? selection.chats.length : 0;
        if (!instructions && !servers && !chats) return null;
        const detail = [instructions || servers ? found(instructions, servers, false) : null, chats ? text.chatCount(chats) : null];
        return <ListRow key={tool.key} icon={<AgentGlyph sourceKey={tool.key} />} title={tool.name}
          description={detail.filter(Boolean).join(" · ")} />;
      })}
      {selection.memory && <ListRow icon={<Sparkles size="md" />} title={text.memory} description={text.pasted} />}
    </Stack>
    <SessionImportNewProjects paths={selection.projects} />
    {selection.chats.length > 0 && <Stack gap="sm">
      <Typo.SectionTitle>{text.willExclude}</Typo.SectionTitle><Typo.Body>{sessions.excludedItems}</Typo.Body>
    </Stack>}
  </WizardFrame>;
}
