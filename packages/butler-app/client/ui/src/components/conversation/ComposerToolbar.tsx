import { useAppLocale } from "@/app/copy.ts";
import { memo } from "react";
import {
  Button,
  ComposerCardToolbar,
  ComposerCardToolbarSpacer,
  ComposerCardExpandedControls,
  ComposerSendButton,
  Stack,
} from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import { useComposerStore } from "./composerStore";
import { useButlerStore } from "@/app/store.ts";
import { agentNoticeLabel } from "@/app/agentRuntime.ts";
import { AccessModeMenu } from "./AccessModeMenu";
import { ComposerAttachmentMenu } from "./ComposerAttachmentMenu";
import { ComposerContextControl } from "./ComposerContextControl";
import { ModelMenu } from "./ModelMenu";
import { ComposerCompactPreview } from "./ComposerCompactPreview";
import { ComposerPlanModeBadge } from "./ComposerPlanModeBadge";
import { useComputerChanges, useComputerConnections } from "@/app/computerEvents";
import { sessionFromNavigation } from "@/app/utils";
import type { useComposerComputers } from "./hooks/useComposerComputers";
import { ComposerLocationSelect } from "./ComposerLocationSelect";
import { ComposerWorkspaceSelect } from "./ComposerWorkspaceSelect";
import { imageRefusalLabel } from "./composerImagePolicy";

export const ComposerToolbar = memo(function ComposerToolbar({ computerRemoved, location }: {
  computerRemoved: boolean; location: ReturnType<typeof useComposerComputers>;
}) {
  useAppLocale();
  const isSending = useComposerStore((store) => store.isSending);
  const activeTurn = useComposerStore((store) => store.activeTurn);
  const canSend = useComposerStore((store) => store.canSend);
  const canStop = useComposerStore((store) => store.canStop);
  const [blockedImage] = useComposerStore((store) => store.blockedAttachments).values();
  const onStop = useComposerStore((store) => store.onStop);
  const reconnecting = useButlerStore((store) => store.liveConnectionLost);
  const agentNotice = useButlerStore((store) => store.agentNotice);
  const computerId = useButlerStore((store) => sessionFromNavigation(store.navigation, store.activeChatId)?.computer_id);
  const computerUnreachable = useComputerConnections((store) => computerId && store.states[computerId] === "unreachable");

  const { selected, notice, sendDisabledReason } = location;
  const copy = appCopy.computers;

  async function openComputerSetup() {
    if (!selected) return;
    useComputerChanges.setState({ setup: selected });
    await useButlerStore.getState().openSettings("computers");
    const { view } = useButlerStore.getState();
    if (view.kind !== "settings" || view.section !== "computers") useComputerChanges.setState({ setup: null });
  }

  const controls = <>
    <AccessModeMenu />
    <ComposerWorkspaceSelect />
    {notice ? (
      <Stack align="row" cross="center" gap="xs" basis="sm" grow maxWidth="full">
        <Stack minWidth="0"><ComposerLocationSelect {...location} /></Stack>
        <Button size="sm" variant="inline" onClick={() => void openComputerSetup()}>
          {selected?.model_state === "chatgpt_sign_in" ? copy.setup.signIn : copy.model.title}
        </Button>
      </Stack>
    ) : <ComposerLocationSelect {...location} />}
    <ComposerPlanModeBadge />
    <ComposerCardToolbarSpacer />
    <ComposerContextControl />
    <ModelMenu />
  </>;

  return (
    <ComposerCardToolbar>
      {!computerRemoved && <ComposerAttachmentMenu />}
      <ComposerCompactPreview placeholder={computerRemoved ? appCopy.computers.removedComputerSend : undefined} />
      {!computerRemoved && (
        <ComposerCardExpandedControls>
          {notice ? <Stack align="row" cross="center" gap="xs" grow wrap>{controls}</Stack> : controls}
        </ComposerCardExpandedControls>
      )}
      {agentNotice ? (
        <ComposerSendButton busy={agentNotice === "restarting"} disabled
          aria-label={agentNoticeLabel(agentNotice)} title={agentNoticeLabel(agentNotice)} />
      ) : computerRemoved ? (
        <ComposerSendButton disabled aria-label={appCopy.composer.send}
          disabledReason={appCopy.computers.removedComputerSend} />
      ) : reconnecting ? (
        <ComposerSendButton busy aria-label={appCopy.feedback.reconnectingShort}
          title={appCopy.feedback.reconnectingShort} />
      ) : computerUnreachable ? (
        <ComposerSendButton disabled aria-label={appCopy.computers.status.disconnected}
          disabledReason={appCopy.computers.status.disconnected} />
      ) : (isSending || activeTurn) && canStop && !canSend ? (
        <ComposerSendButton mode="stop" aria-label={appCopy.composer.stop} onClick={onStop} />
      ) : (
        <ComposerCardExpandedControls>
          <ComposerSendButton
            aria-label={appCopy.composer.send}
            disabled={!canSend || Boolean(sendDisabledReason)}
            disabledReason={sendDisabledReason ?? (blockedImage ? imageRefusalLabel(blockedImage) : undefined)}
          />
        </ComposerCardExpandedControls>
      )}
    </ComposerCardToolbar>
  );
});
