import { appCopy, useAppLocale } from "@/app/copy";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { AgentImportItems } from "../AgentImportItems";
import { countItems } from "../agentItems";
import { choiceOf } from "../wizardSteps";
import { StepActions, WizardFrame } from "./WizardFrame";

export function ItemsPage() {
  useAppLocale();
  const state = useImportWizardStore();
  const { wizard: text } = appCopy.settings.agentImport;
  const source = state.sources.find(source => source.key === state.itemsKey);
  if (!source) return null;
  const choice = choiceOf(state, source);
  return <WizardFrame title={text.itemsTitle(source.name)} description={source.conversations ? text.itemsBodyChats : text.itemsBody}
    actions={<StepActions label={countItems(source, choice) ? text.next : text.skip} />}>
    <AgentImportItems source={source} choice={choice} busy={false} label={text.steps.items}
      onInstructions={() => state.setChoice(source.key, { ...choice, instructions: !choice.instructions })}
      onServer={name => state.setChoice(source.key, { ...choice, servers: choice.servers.includes(name)
        ? choice.servers.filter(server => server !== name) : [...choice.servers, name] })} />
  </WizardFrame>;
}
