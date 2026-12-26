import type {
  AccessMode,
  ComposerControls,
  MessageFileRef,
  ReasoningEffort,
} from "../../../app/types.ts";
import { useComposerStore } from "../composerStore";

interface SubmitAttachment {
  file: MessageFileRef;
}

/** The shown model, when the agent would otherwise run another one. */
export function substitutedModel(): Pick<ComposerControls, "model" | "reasoningEffort"> {
  const { model, modelSubstituted, reasoning } = useComposerStore.getState();
  return modelSubstituted ? { model, reasoningEffort: reasoning } : {};
}

export function composerControlsForSubmit(input: {
  model: string;
  reasoning: ReasoningEffort;
  accessMode: AccessMode;
  planMode: boolean;
  controlsTouched: boolean;
  planModeBlocked: boolean;
  activeTurn: boolean;
  attachments: SubmitAttachment[];
}): ComposerControls {
  return {
    ...substitutedModel(),
    ...(input.controlsTouched
      ? {
          model: input.model,
          reasoningEffort: input.reasoning,
          accessMode: input.accessMode,
          planMode: input.planMode,
        }
      : {}),
    // The agent would otherwise apply a stored mode the composer cannot show.
    ...(input.planModeBlocked ? { planMode: false } : {}),
    queuePolicy: input.activeTurn ? "enqueue_if_busy" : "send_now",
    attachments: input.attachments.map((attachment) => attachment.file),
  };
}
