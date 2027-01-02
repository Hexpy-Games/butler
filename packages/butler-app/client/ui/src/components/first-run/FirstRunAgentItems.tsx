import { appCopy } from "@/app/copy";
import { SetupWizardStepAction, Typo } from "@/butler-ds";
import type { AgentImportSource } from "../settings/agentImportApi";
import { FirstRunStepCard } from "./FirstRunStepCard";
import { AgentImportItems } from "../imports/AgentImportItems";
import type { FirstRunFlow } from "./useFirstRunFlow";

/**
 * Import, one page per chosen tool: its instruction file and each MCP server as pick cards, all picked at
 * first. Next opens the next tool; the last page imports every tool's choice (or moves on when none is on).
 */
export function FirstRunAgentItems({ flow, source }: { flow: FirstRunFlow; source: AgentImportSource }) {
  const text = { ...flow.copy, ...flow.copy.import };
  const { agentPicks: picks, agentImport: imp } = flow;
  const index = picks.page;
  const total = picks.tools.length;
  const choice = picks.choiceOf(source);
  const action = index < total - 1
    ? <SetupWizardStepAction forward onClick={() => picks.open(index + 1)}>{text.next}</SetupWizardStepAction>
    : picks.anyOn
      ? <SetupWizardStepAction forward disabled={imp.busy} onClick={() => void picks.importAll()}>{imp.busy ? text.importing : text.importAction}</SetupWizardStepAction>
      : <SetupWizardStepAction forward onClick={flow.finishImport}>{text.next}</SetupWizardStepAction>;
  return (
    <FirstRunStepCard flow={flow} contentKey={`agents:${source.key}`} title={text.agentItemsTitle(source.name)}
      titleId="first-run-agent-items-title" description={text.agentItemsProgress(source.name, index + 1, total)}
      onBack={() => picks.open(index - 1)} actions={action}
    >
      <AgentImportItems source={source} choice={choice} busy={imp.busy} labelledBy="first-run-agent-items-title"
        onInstructions={() => picks.toggleInstructions(source)} onServer={name => picks.toggleServer(source, name)} />
      {imp.error ? <Typo.Caption role="alert" tone="danger">{appCopy.settings.agentImport.failed}</Typo.Caption> : null}
    </FirstRunStepCard>
  );
}
