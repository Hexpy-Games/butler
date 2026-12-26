import { memo } from "react";
import type { MessageRecord } from "@/app/types.ts";
import { useButlerStore } from "@/app/store.ts";
import { FailureNotice } from "./FailureNotice";
import { MessageRetryActions } from "./MessageRetryActions";
import { substitutedModel } from "./hooks/composerSubmitControls";

export const AssistantFailureNotice = memo(function AssistantFailureNotice({
  message,
}: {
  message: MessageRecord;
}) {
  const retryingTurnId = useButlerStore((state) => state.retryingTurnId);
  const retryTurn = useButlerStore((state) => state.retryTurn);
  const retryTurnWithCurrentControls = useButlerStore(
    (state) => state.retryTurnWithCurrentControls,
  );
  if (message.superseded) return null;
  return (
    <FailureNotice
      message={message}
      onRetryTurn={retryTurn}
      onRetryTurnWithCurrentControls={(id) => retryTurnWithCurrentControls(id, substitutedModel())}
      retryingTurnId={retryingTurnId ?? null}
    />
  );
});

export const MessageRetryActionsContainer = memo(
  function MessageRetryActionsContainer({
    turnId,
    withCurrentControls,
  }: {
    turnId: string;
    withCurrentControls: boolean;
  }) {
    const retryingTurnId = useButlerStore((state) => state.retryingTurnId);
    const retryTurn = useButlerStore((state) => state.retryTurn);
    const retryTurnWithCurrentControls = useButlerStore(
      (state) => state.retryTurnWithCurrentControls,
    );
    return (
      <MessageRetryActions
        turnId={turnId}
        retryingTurnId={retryingTurnId}
        withCurrentControls={withCurrentControls}
        onRetryTurn={retryTurn}
        onRetryTurnWithCurrentControls={(id) => retryTurnWithCurrentControls(id, substitutedModel())}
      />
    );
  },
);
