import { AlertCircle, Button, Inline, Notice, SetupStageStep, Stack } from "@/butler-ds";
import type { ComponentProps, ReactNode } from "react";
import { MemoryModelStatus } from "./MemoryModelStatus";
import { PreparationFailure, PreparationLine } from "./FirstRunPrepStatus";
import type { FirstRunFlow } from "./useFirstRunFlow";

type FirstRunStepCardProps = Omit<ComponentProps<typeof SetupStageStep>, "backLabel"> & {
  flow: FirstRunFlow;
  /**
   * The screen shows preparation: its one-line status in the footer, beside any `footerStart`, and a failure (of
   * setup or of the memory model) in the body above the footer.
   */
  preparation?: boolean;
};

/** Product copy and state around one DS question. */
export function FirstRunStepCard({ flow, children, preparation, footerStart, titleId = "first-run-step-title", ...props }: FirstRunStepCardProps) {
  const memoryStatus = <MemoryModelStatus model={flow.readiness.memory_model} language={flow.language} retry={flow.retryPreparation} />;
  const memoryFailed = flow.readiness.memory_model?.state === "failed";
  return (
    <SetupStageStep {...props} backLabel={flow.copy.back} titleId={titleId}
      footerStart={preparation
        ? <PreparationFooter flow={flow} memoryStatus={memoryFailed ? null : memoryStatus}>{footerStart}</PreparationFooter>
        : footerStart}>
      {children}
      {preparation ? <PreparationFailure flow={flow} /> : null}
      {flow.screen === "connect" || (preparation && memoryFailed) ? memoryStatus : null}
      {flow.commit.failed && flow.view.kind !== "signin" ? (
        <Stack gap="none" role="alert">
          <Notice tone="error" icon={<AlertCircle size="md" />} message={flow.copy.finishFailed}
            action={<Button size="sm" variant="outline" onClick={flow.commit.retry}>{flow.copy.retry}</Button>} />
        </Stack>
      ) : null}
    </SetupStageStep>
  );
}

function PreparationFooter({ flow, memoryStatus, children }: Pick<FirstRunStepCardProps, "flow" | "children"> & {
  memoryStatus: ReactNode;
}) {
  return (
    <Stack gap="sm">
      {flow.readiness.status === "failed" ? null : (
        <Inline gap="md" cross="center" wrap>
          <PreparationLine flow={flow} />
          {children}
        </Inline>
      )}
      {memoryStatus}
    </Stack>
  );
}
