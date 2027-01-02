import { appCopy } from "@/app/copy";
import { Button, Notice, SetupWizardStepAction, Tooltip } from "@/butler-ds";
import { ChatGptCodexSignInCard } from "../chatgpt/ChatGptCodexSignInCard";
import { FirstRunStepCard } from "./FirstRunStepCard";
import type { FirstRunFlow } from "./useFirstRunFlow";
import { useJoinWhenSigned } from "./useJoinWhenSigned";
export function FirstRunCodexSignIn({ flow }: { flow: FirstRunFlow }) {
  const { copy, codexSignIn, codexAccount, commit } = flow;
  const active = codexSignIn.phase === "starting" || codexSignIn.phase === "waiting";
  const failed = codexSignIn.phase === "failed" || codexSignIn.phase === "timedout";
  const signed = !active && !failed && (codexAccount.account?.status === "signed_in" || codexSignIn.view?.status === "completed");
  const connected = commit.connected?.cardId === "chatgptCodex";
  const next = () => { if (connected) flow.leaveAi(); else flow.connectCodex(); };
  useJoinWhenSigned(flow, "chatgptCodex", signed, flow.connectCodex);
  return <FirstRunStepCard flow={flow} onBack={flow.backToList} contentKey={`signin:${signed ? "signed" : codexSignIn.phase}`}
    title={signed ? copy.readyTitle(copy.providerNames.chatgptCodex) : appCopy.chatgptCodex.signIn}
    description={signed ? undefined : appCopy.chatgptCodex.hint}
    actions={<>
      {codexSignIn.phase === "waiting" ? <SetupWizardStepAction onClick={() => void codexSignIn.cancel()}>{copy.cancel}</SetupWizardStepAction> : null}
      {flow.mode === "first-run" && !connected ? null : <Tooltip label={!connected && !signed ? copy.connectFirst : ""}>
        <SetupWizardStepAction forward disabled={!connected && (!signed || commit.committing)} onClick={next}>{copy.next}</SetupWizardStepAction>
      </Tooltip>}
    </>}>
    <ChatGptCodexSignInCard signIn={codexSignIn} account={codexAccount.account} firstRun />
    {commit.failed ? <Notice tone="error" message={copy.finishFailed} action={<Button size="sm" onClick={commit.retry}>{copy.retry}</Button>} /> : null}
  </FirstRunStepCard>;
}
