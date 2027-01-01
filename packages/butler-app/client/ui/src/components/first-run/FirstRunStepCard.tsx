import { AlertCircle, Button, Inline, Notice, SetupStageStep, Stack } from "@/butler-ds";
import type { ComponentProps } from "react";
import { MemoryModelStatus } from "./MemoryModelStatus";
import { PreparationFailure, PreparationLine } from "./FirstRunPrepStatus";
import type { FirstRunFlow } from "./useFirstRunFlow";

type FirstRunStepCardProps = Omit<ComponentProps<typeof SetupStageStep>, "backLabel"> & {
  flow: FirstRunFlow;
  /**
   * The screen shows preparation, and this is where its one-line status goes: in the footer beside any `footerStart`,
   * or, where the actions leave it no room, on its own line in the body. A failure and the memory model's download are
   * always content, in the body above the footer.
   */
  preparation?: "footer" | "body";
};

/** Product copy and state around one DS question. */
export function FirstRunStepCard({ flow, children, preparation, footerStart, titleId = "first-run-step-title", ...props }: FirstRunStepCardProps) {
  return (
    <SetupStageStep {...props} backLabel={flow.copy.back} titleId={titleId}
      footerStart={preparation
        ? <PreparationFooter flow={flow} line={preparation === "footer"}>{footerStart}</PreparationFooter>
        : footerStart}>
      {children}
      {preparation ? <PreparationFailure flow={flow} /> : null}
      {preparation || flow.screen === "connect" ? (
        <MemoryModelStatus model={flow.readiness.memory_model} language={flow.language} retry={flow.retryPreparation} />
      ) : null}
      {preparation === "body" ? <PreparationLine flow={flow} /> : null}
      {flow.commit.failed && flow.view.kind !== "signin" ? (
        <Stack gap="none" role="alert">
          <Notice tone="error" icon={<AlertCircle size="md" />} message={flow.copy.finishFailed}
            action={<Button size="sm" variant="outline" onClick={flow.commit.retry}>{flow.copy.retry}</Button>} />
        </Stack>
      ) : null}
    </SetupStageStep>
  );
}

function PreparationFooter({ flow, line, children }: Pick<FirstRunStepCardProps, "flow" | "children"> & { line: boolean }) {
  if (flow.readiness.status === "failed") return null;
  return (
    <Inline gap="md" cross="center" wrap>
      {line ? <PreparationLine flow={flow} /> : null}
      {children}
    </Inline>
  );
}
