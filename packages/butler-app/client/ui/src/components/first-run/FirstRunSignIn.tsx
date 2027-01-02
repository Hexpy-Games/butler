import { appCopy } from "@/app/copy";
import { Button, ButtonContainer, Notice, SetupWizardStepAction, Tooltip } from "@/butler-ds";
import { ChatGptSignInCard } from "../chatgpt/ChatGptSignInCard";
import { FirstRunStepCard } from "./FirstRunStepCard";
import type { FirstRunFlow } from "./useFirstRunFlow";
import { useJoinWhenSigned } from "./useJoinWhenSigned";

export function FirstRunSignIn({ flow }: { flow: FirstRunFlow }) {
  const { copy, signIn, chatgpt, commit } = flow;
  const active = signIn.phase === "starting" || signIn.phase === "waiting";
  const failed = signIn.phase === "failed" || signIn.phase === "timedout";
  const signed = !active && !failed && (chatgpt.account?.status === "signed_in" || signIn.view?.status === "completed" && signIn.view.plan_enabled !== false || signIn.view?.status === "profile_exists");
  const off = !active && !failed && (chatgpt.account?.status === "plan_off" || signIn.view?.plan_enabled === false);
  const connected = commit.connected?.cardId === "chatgpt";
  const next = () => { if (connected) flow.leaveAi(); else flow.connectChatGpt(); };
  // The first run signs in with one action and connects by itself.
  const joining = flow.mode === "first-run" && !connected;
  const idle = joining && signIn.phase === "idle" && !signed && !off;
  useJoinWhenSigned(flow, "chatgpt", signed && !off, flow.connectChatGpt);
  return <FirstRunStepCard flow={flow} onBack={flow.backToList} contentKey={`signin:${off ? "off" : signed ? "signed" : signIn.phase}`}
    title={off ? copy.signInPlanOff : signed ? copy.readyTitle("ChatGPT") : copy.signInTitle("ChatGPT")}
    description={off ? copy.signInPlanOffBody : signed ? undefined : copy.signInBody}
    actions={<>
      {signIn.phase === "waiting" ? <SetupWizardStepAction onClick={() => void signIn.cancel()}>{copy.cancel}</SetupWizardStepAction> : null}
      {idle ? <SetupWizardStepAction forward onClick={() => void signIn.start({ kind: "default" })}>{appCopy.chatgptPlan.continue}</SetupWizardStepAction> : null}
      {joining ? null : <Tooltip label={!connected && (!signed || off) ? copy.connectFirst : ""}>
        <SetupWizardStepAction forward disabled={!connected && (!signed || off || commit.committing)} onClick={next}>{copy.next}</SetupWizardStepAction>
      </Tooltip>}
    </>}>
    {off ? <ButtonContainer size="sm" justify="end"><Button size="sm" onClick={() => void signIn.start({ kind: "enable_plan" })}>{appCopy.chatgptPlan.turnOn}</Button></ButtonContainer>
      : idle ? null : <ChatGptSignInCard signIn={signIn} account={chatgpt.account} firstRun />}
    {commit.failed ? <Notice tone="error" message={copy.finishFailed} action={<Button size="sm" onClick={commit.retry}>{copy.retry}</Button>} /> : null}
  </FirstRunStepCard>;
}
