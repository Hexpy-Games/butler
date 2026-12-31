import { memo } from "react";
import { showLatestMessages } from "@/app/messageNavigation";
import type { MessageRecord } from "@/app/types.ts";
import { useButlerStore } from "@/app/store.ts";
import { FailureNotice } from "./FailureNotice";
import { MessageRetryActions } from "./MessageRetryActions";
import { substitutedModel } from "./hooks/composerSubmitControls";

function retryTurn(id: string) {
  showLatestMessages();
  return useButlerStore.getState().retryTurn(id);
}

function retryTurnWithCurrentControls(id: string) {
  showLatestMessages();
  return useButlerStore.getState().retryTurnWithCurrentControls(id, substitutedModel());
}

export const AssistantFailureNotice = memo(function AssistantFailureNotice({
  message,
}: {
  message: MessageRecord;
}) {
  const retryingTurnId = useButlerStore((state) => state.retryingTurnId);
  if (message.superseded) return null;
  return (
    <FailureNotice
      message={message}
      onRetryTurn={retryTurn}
      onRetryTurnWithCurrentControls={retryTurnWithCurrentControls}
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
    return (
      <MessageRetryActions
        turnId={turnId}
        retryingTurnId={retryingTurnId}
        withCurrentControls={withCurrentControls}
        onRetryTurn={retryTurn}
        onRetryTurnWithCurrentControls={retryTurnWithCurrentControls}
      />
    );
  },
);
