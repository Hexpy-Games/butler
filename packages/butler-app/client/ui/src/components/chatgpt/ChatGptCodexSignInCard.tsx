import { appCopy, useAppLocale } from "@/app/copy";
import { AlertCircle, Button, ButtonContainer, CheckCircle2, CopyButton, Globe2, Notice, ProviderLogo, RollingSwap, Skeleton, Spinner, Stack } from "@/butler-ds";
import type { ChatGptAccountView } from "@/app/setupSignIn";
import type { useSignIn } from "../first-run/useSignIn";
interface Props {
  signIn: ReturnType<typeof useSignIn>;
  account: ChatGptAccountView | null;
  firstRun?: boolean;
  editing?: boolean;
  onSignOut?: () => void;
}
/** The legacy-method sign-in card in setup and model settings. */
export function ChatGptCodexSignInCard({ signIn, account, firstRun = false, editing = false, onSignOut }: Props) {
  useAppLocale();
  const copy = appCopy.chatgptSignIn, codex = appCopy.chatgptCodex, plan = appCopy.chatgptPlan;
  const waiting = signIn.phase === "waiting" || signIn.phase === "starting";
  const failed = signIn.phase === "failed", timedout = signIn.phase === "timedout";
  const signed = !waiting && !failed && !timedout && (account ? account.status === "signed_in" : signIn.view?.status === "completed");
  const loading = editing && account === null && signIn.phase === "idle";
  const again = !signed && account?.status === "sign_in_required";
  const code = signIn.view?.error;
  const reason = code === "oauth_callback_port_unavailable" ? codex.portBusy
    : code === "oauth_discovery_unavailable" ? appCopy.firstRun.signInDiscoveryOffline : copy.failed;
  const line = waiting ? copy.pending : timedout ? copy.timedOut : failed ? reason
    : signed ? [copy.complete, account?.label ?? signIn.account].filter(Boolean).join(" · ")
    : again ? codex.again : firstRun ? "" : codex.hint;
  const start = () => { void signIn.start({ kind: "codex" }); };
  const icon = loading ? undefined : waiting ? <Spinner size={16} /> : signed ? <CheckCircle2 size="md" />
    : failed || timedout || again ? <AlertCircle size="md" /> : <ProviderLogo name="openai" />;
  const actions = <ButtonContainer size="sm" justify="end">
      {waiting ? <>
        {signIn.canCopyLink ? <CopyButton label={copy.copy} copiedLabel={copy.copied} copied={signIn.copied} onCopy={() => void signIn.copyLink()} /> : null}
        <Button size="sm" iconStart={<Globe2 size="sm" />} disabled={!signIn.canCopyLink} onClick={signIn.reopen}>{copy.open}</Button>
      </> : failed || timedout ? <Button size="sm" onClick={start}>{copy.restart}</Button>
        : signed ? <>
          <Button size="sm" variant="inline" onClick={start}>{plan.otherAccount}</Button>
          {editing ? <Button size="sm" variant="outline" onClick={onSignOut}>{plan.signOut}</Button> : null}
        </> : <Button size="sm" onClick={start}>{codex.signIn}</Button>}
    </ButtonContainer>;
  return <Notice tone={failed ? "error" : "neutral"} icon={icon}
    message={loading || line ? <Stack as="span" gap="sm" aria-busy={loading || undefined}><RollingSwap itemKey={loading ? "loading" : line}>{loading ? <Skeleton height="line" width="full" label={appCopy.interfaceDetails.loading} /> : line}</RollingSwap>{!loading ? actions : null}</Stack> : ""}
    action={!loading && !line ? actions : undefined} />;
}
