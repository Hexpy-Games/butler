import { FirstRunCodexSignIn } from "./FirstRunCodexSignIn";
import { FirstRunCustomServer } from "./FirstRunCustomServer";
import { FirstRunKeyForm } from "./FirstRunKeyForm";
import { FirstRunModelPicker } from "./FirstRunModelPicker";
import { FirstRunPrepStatus } from "./FirstRunPrepStatus";
import { FirstRunProviderList } from "./FirstRunProviderList";
import { FirstRunSignIn } from "./FirstRunSignIn";
import { FirstRunStepCard } from "./FirstRunStepCard";
import type { FirstRunFlow } from "./useFirstRunFlow";

/** The AI step: the connection options. A saved connection after a relaunch only waits for the agent. */
export function FirstRunConnect({ flow }: { flow: FirstRunFlow }) {
  const { copy, view } = flow;
  if (flow.screen === "finishing") return <FirstRunFinishing flow={flow} />;
  return view.kind === "list" ? <FirstRunProviderList flow={flow} />
    : view.kind === "signin" ? view.cardId === "chatgptCodex" ? <FirstRunCodexSignIn flow={flow} /> : <FirstRunSignIn flow={flow} />
      : view.kind === "key" ? <FirstRunKeyForm cardId={view.cardId} flow={flow} key={view.cardId} />
        : view.kind === "custom" ? <FirstRunCustomServer flow={flow} />
          : <FirstRunModelPicker apiKey={view.apiKey} cardId="other" flow={flow} options={view.options} title={copy.customTitle} />;
}

export function FirstRunFinishing({ flow }: { flow: FirstRunFlow }) {
  return (
    <FirstRunStepCard flow={flow} contentKey="finishing" title={flow.copy.finishing} onBack={flow.backFromFinishing}
      footerStart={<FirstRunPrepStatus flow={flow} />} />
  );
}
