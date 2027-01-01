import { AlertCircle, Button, Notice, SetupStageStep, Stack } from "@/butler-ds";
import type { ComponentProps } from "react";
import { MemoryModelStatus } from "./MemoryModelStatus";
import type { FirstRunFlow } from "./useFirstRunFlow";

type FirstRunStepCardProps = Omit<ComponentProps<typeof SetupStageStep>, "backLabel"> & { flow: FirstRunFlow };

/** Product copy and state around one DS question. */
export function FirstRunStepCard({ flow, children, titleId = "first-run-step-title", ...props }: FirstRunStepCardProps) {
  return (
    <SetupStageStep {...props} backLabel={flow.copy.back} titleId={titleId}>
      {children}
      {flow.screen === "connect" ? (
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
