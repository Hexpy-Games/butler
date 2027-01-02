import { appCopy, useAppLocale } from "@/app/copy";
import { Button, CheckCard, CheckCardList, SetupWizardStepAction, Sparkles } from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { AgentGlyph } from "../../first-run/AgentGlyph";
import { agentItems, allItems } from "../agentItems";
import { hasNew, toolPicked } from "../wizardSteps";
import { StepActions, WizardError, WizardFrame, WizardLoading } from "./WizardFrame";

export function ToolsPage() {
  useAppLocale();
  const state = useImportWizardStore();
  const memoryEnabled = useSettingsUIStore(settings => Boolean(settings.personalization?.profiling.enabled));
  const { sources, sourcesState, load, server } = state;
  const { wizard: text, found } = appCopy.settings.agentImport;
  const loading = sourcesState === "loading";
  const failed = sourcesState === "failed";
  const empty = sourcesState === "ready" && !sources.length;
  const any = sources.some(source => toolPicked(state, source)) || (memoryEnabled && state.memoryPicked);
  return <WizardFrame title={text.toolsTitle} description={empty ? text.noneFound : text.toolsBody}
    start={server?.state === "idle" && server.undoable
      ? <Button size="lg" variant="ghost" onClick={state.beginUndo}>{text.undoLast}</Button> : undefined}
    actions={<StepActions first disabledReason={loading ? text.searching : any ? undefined : text.pickOne}>
      {empty && <SetupWizardStepAction onClick={() => void load()}>{text.searchAgain}</SetupWizardStepAction>}
    </StepActions>}>
    {loading && <WizardLoading label={text.searching} />}
    {failed && <WizardError message={text.searchFailed} retry={() => void load()} />}
    {!loading && <CheckCardList label={text.steps.tools}>
      {sources.map(source => {
        const items = allItems(source);
        const existing = source.instructions_existing || agentItems(source).servers.some(server => server.existing);
        return <CheckCard key={source.key} data-agent-import-source={source.key} icon={<AgentGlyph sourceKey={source.key} />}
          title={source.name} checked={toolPicked(state, source)} disabled={!hasNew(source)}
          description={!hasNew(source) && existing ? text.allImported : found(items.instructions, items.servers.length, Boolean(source.conversations))}
          onCheckedChange={checked => state.setTool(source.key, checked)} />;
      })}
      <CheckCard icon={<Sparkles size="md" />} title={text.memory}
        description={memoryEnabled ? text.memoryHint : text.memoryOff} disabledReason={memoryEnabled ? undefined : text.memoryOffHint}
        checked={memoryEnabled && state.memoryPicked} onCheckedChange={state.pickMemory} />
    </CheckCardList>}
  </WizardFrame>;
}
