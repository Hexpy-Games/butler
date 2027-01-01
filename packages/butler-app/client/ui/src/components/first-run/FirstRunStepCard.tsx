import { AlertCircle, Button, Inline, Notice, SetupStageStep, Stack } from "@/butler-ds";
import type { ComponentProps } from "react";
import { MemoryModelStatus } from "./MemoryModelStatus";
import { PreparationFailure, PreparationLine } from "./FirstRunPrepStatus";
import type { FirstRunFlow } from "./useFirstRunFlow";

type FirstRunStepCardProps = Omit<ComponentProps<typeof SetupStageStep>, "backLabel"> & {
  flow: FirstRunFlow;
  /**
   * The screen shows preparation. Only its one-line status is in the footer, beside any `footerStart`; a failure and
   * the memory model's download are content, in the body above the footer, where the actions cannot squeeze them.
   */
  preparation?: boolean;
};

/** Product copy and state around one DS question. */
export function FirstRunStepCard({ flow, children, preparation, footerStart, titleId = "first-run-step-title", ...props }: FirstRunStepCardProps) {
  return (
    <SetupStageStep {...props} backLabel={flow.copy.back} titleId={titleId}
      footerStart={preparation ? <PreparationFooter flow={flow}>{footerStart}</PreparationFooter> : footerStart}>
      {children}
      {preparation ? <PreparationFailure flow={flow} /> : null}
      {preparation || flow.screen === "connect" ? (
        <MemoryModelStatus model={flow.readiness.memory_model} language={flow.language} retry={flow.retryPreparation} />
      ) : null}
      {flow.commit.failed && flow.view.kind !== "signin" ? (
        <Stack gap="none" role="alert">
          <Notice tone="error" icon={<AlertCircle size="md" />} message={flow.copy.finishFailed}
            action={<Button size="sm" variant="outline" onClick={flow.commit.retry}>{flow.copy.retry}</Button>} />
        </Stack>
      ) : null}
    </SetupStageStep>
  );
}

function PreparationFooter({ flow, children }: Pick<FirstRunStepCardProps, "flow" | "children">) {
  if (flow.readiness.status === "failed") return null;
  return (
    <Inline gap="md" cross="center" wrap>
      <PreparationLine flow={flow} />
      {children}
    </Inline>
  );
}
