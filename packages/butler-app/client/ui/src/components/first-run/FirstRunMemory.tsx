import { FileText, SetupAnswer, SetupAnswers, SetupWizardStepAction, Sparkles } from "@/butler-ds";
import { FirstRunPrepStatus } from "./FirstRunPrepStatus";
import { FirstRunStepCard } from "./FirstRunStepCard";
import type { FirstRunFlow } from "./useFirstRunFlow";

/** Memory model or word matching: nothing is preselected on a fresh install, and a pick moves on. */
export function FirstRunMemory({ flow }: { flow: FirstRunFlow }) {
  const { copy, memory } = flow;
  const options = [
    { value: "on" as const, icon: <Sparkles size="md" />, title: copy.memoryChoice.on, description: copy.memoryModel.description(memory.sizeMB) },
    { value: "off" as const, icon: <FileText size="md" />, title: copy.memoryChoice.off, description: copy.memoryChoice.offDescription },
  ];
  return (
    <FirstRunStepCard flow={flow} title={copy.memoryChoice.title} titleId="first-run-memory-title"
      description={copy.memoryChoice.lede} onBack={flow.backFromMemory}
      footerStart={memory.available && flow.readiness.status === "ready" ? undefined : <FirstRunPrepStatus flow={flow} />}
      actions={memory.value
        ? <SetupWizardStepAction forward disabled={memory.saving} onClick={memory.next}>{copy.next}</SetupWizardStepAction>
        : undefined}
    >
      <SetupAnswers columns={2} labelledBy="first-run-memory-title">
        {options.map(({ value, icon, title, description }) => (
          <SetupAnswer data-memory-choice={value} key={value} icon={icon} title={title} description={description}
            selected={memory.value === value} onClick={() => memory.pick(value)} />
        ))}
      </SetupAnswers>
    </FirstRunStepCard>
  );
}
