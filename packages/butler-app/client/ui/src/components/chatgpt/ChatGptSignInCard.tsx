import { appCopy, useAppLocale } from "@/app/copy";
import { AlertCircle, Button, ButtonContainer, CheckCircle2, CopyButton, Globe2, Notice, ProviderLogo, RollingSwap, Skeleton, Spinner, Stack, Tooltip } from "@/butler-ds";
import type { ChatGptAccountView } from "@/app/setupSignIn";
import type { useSignIn } from "../first-run/useSignIn";
interface Props {
  signIn: ReturnType<typeof useSignIn>;
  account: ChatGptAccountView | null;
  firstRun?: boolean;
  editing?: boolean;
  onSignOut?: () => void;
}
export function LegacySignInButton({ signIn }: { signIn: ReturnType<typeof useSignIn> }) {
  if (!signIn.legacy) return null;
  const copy = appCopy.chatgptSignIn;
  return <Tooltip label={copy.legacyHint}><Button size="sm" variant="inline" onClick={() => void signIn.start({ kind: "legacy" })}>{copy.legacy}</Button></Tooltip>;
}
/** The same explicit-action sign-in card in setup and model settings. */
export function ChatGptSignInCard({ signIn, account, firstRun = false, editing = false, onSignOut }: Props) {
  useAppLocale();
  const copy = appCopy.chatgptSignIn, plan = appCopy.chatgptPlan;
  const waiting = signIn.phase === "waiting" || signIn.phase === "starting";
  const failed = signIn.phase === "failed", timedout = signIn.phase === "timedout";
  const off = !waiting && !failed && !timedout && (account?.status === "plan_off" || signIn.view?.plan_enabled === false);
  const signed = !off && !waiting && !failed && !timedout && (account ? account.status === "signed_in" : signIn.view?.status === "completed" || signIn.view?.status === "profile_exists");
  const signedLegacy = signed && (account ? account.sign_in === "legacy" : signIn.kind === "legacy");
  const legacyActive = (waiting || failed || timedout) && signIn.kind === "legacy";
  const loading = editing && account === null && signIn.phase === "idle";
  const again = !signed && (off || editing || account?.status === "sign_in_required" || account?.status === "legacy_sign_in_required");
  const code = signIn.view?.error;
  const reason = code === "oauth_account_mismatch" ? appCopy.firstRun.signInAccountMismatch
    : code === "oauth_discovery_unavailable" ? appCopy.firstRun.signInDiscoveryOffline
    : code === "oauth_callback_port_unavailable" && signIn.kind === "legacy" ? copy.legacyPortBusy : copy.failed;
  const line = waiting ? copy.pending : timedout ? copy.timedOut : failed ? reason
    : off ? plan.planOff : signed ? [signedLegacy ? copy.legacyComplete : copy.complete, account?.label ?? signIn.account].filter(Boolean).join(" · ")
    : again ? plan.signInAgainHint : firstRun ? "" : copy.idle;
  const start = (kind: "default" | "new_account" | "legacy" = "default") => { void signIn.start({ kind }); };
  const icon = loading ? undefined : waiting ? <Spinner size={16} /> : signed ? <CheckCircle2 size="md" />
    : failed || timedout || again ? <AlertCircle size="md" /> : <ProviderLogo name="openai" />;
  const second = legacyActive ? <Button size="sm" variant="inline" onClick={() => void signIn.start({ force: true })}>{plan.continue}</Button>
    : signedLegacy || (firstRun && signed) ? null : <LegacySignInButton signIn={signIn} />;
  const actions = <ButtonContainer size="sm" justify="end">
      {waiting ? <>
        {second}
        {signIn.canCopyLink ? <CopyButton label={copy.copy} copiedLabel={copy.copied} copied={signIn.copied} onCopy={() => void signIn.copyLink()} /> : null}
        <Button size="sm" iconStart={<Globe2 size="sm" />} disabled={!signIn.canCopyLink} onClick={signIn.reopen}>{copy.open}</Button>
      </> : failed || timedout ? <>
        {second}
        <Button size="sm" onClick={() => void signIn.start(legacyActive ? { kind: "legacy" } : { force: true })}>{copy.restart}</Button>
      </> : <>
        {second}
        {signed || again ? <Button size="sm" variant="inline" onClick={() => start(signedLegacy ? "legacy" : "new_account")}>{plan.otherAccount}</Button> : null}
        {signed ? editing ? <Button size="sm" variant="outline" onClick={onSignOut}>{plan.signOut}</Button> : null
          : <Button size="sm" onClick={() => off ? void signIn.start({ kind: "enable_plan" }) : start()}>{off ? plan.turnOn : plan.continue}</Button>}
      </>}
    </ButtonContainer>;
  return <Notice tone={failed ? "error" : "neutral"} icon={icon}
    message={loading || line ? <Stack as="span" gap="sm" aria-busy={loading || undefined}><RollingSwap itemKey={loading ? "loading" : line}>{loading ? <Skeleton height="line" width="full" label={appCopy.interfaceDetails.loading} /> : line}</RollingSwap>{!loading ? actions : null}</Stack> : ""}
    action={!loading && !line ? actions : undefined} />;
}
