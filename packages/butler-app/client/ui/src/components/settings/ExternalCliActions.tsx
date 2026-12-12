import { useState, type ReactNode } from "react";
import { appCopy } from "@/app/copy";
import { openExternalSignIn } from "@/app/openExternalSignIn";
import { Button, ButtonContainer, CopyButton, Typo } from "@/butler-ds";
import type { ExternalCli } from "./externalClisApi";
import type { useExternalClis } from "./hooks/useExternalClis";

const INSTALL_GUIDE_URLS: Record<string, string> = {
  "claude-subscription": "https://code.claude.com/docs/en/setup",
  agy: "https://antigravity.google/docs/cli/install",
};

const UPDATE_COMMANDS: Record<string, string> = {
  "claude-subscription": "claude update",
  agy: "agy update",
};

function CommandCopy({ command }: { command: string }) {
  return (
    <>
      <Typo.Code>{command}</Typo.Code>
      <CopyButton label={command} copiedLabel={appCopy.chatgptSignIn.copied} text={command} />
    </>
  );
}

function CopyUrlButton({ url }: { url: string }) {
  const copy = appCopy.settings.mySubscriptions;
  const [copied, setCopied] = useState(false);
  const copyUrl = async () => {
    await navigator.clipboard?.writeText(url);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };
  return (
    <Button size="sm" variant="outline" onClick={() => void copyUrl()}>
      {copied ? appCopy.chatgptSignIn.copied : copy.copyUrl}
    </Button>
  );
}

function SignedOutCliActions({
  cli,
  externalClis,
  recheckButton,
}: {
  cli: ExternalCli;
  externalClis: ReturnType<typeof useExternalClis>;
  recheckButton: ReactNode;
}) {
  const copy = appCopy.settings.mySubscriptions;
  if (!cli.can_sign_in) {
    return (
      <ButtonContainer size="sm" justify="end">
        <CommandCopy command="agy login" />
        {recheckButton}
      </ButtonContainer>
    );
  }
  if (cli.login?.status === "pending") {
    const authUrl = cli.login.auth_url;
    return (
      <ButtonContainer size="sm" justify="end">
        {authUrl && <CopyUrlButton url={authUrl} />}
        <Button
          size="sm"
          variant="outline"
          disabled={externalClis.busy}
          onClick={() => void externalClis.cancelLogin()}
        >
          {copy.cancel}
        </Button>
        {authUrl && (
          <Button size="sm" onClick={() => openExternalSignIn(authUrl)}>
            {copy.openSignIn}
          </Button>
        )}
      </ButtonContainer>
    );
  }
  return (
    <ButtonContainer size="sm" justify="end">
      <Button
        size="sm"
        disabled={externalClis.busy}
        onClick={() => void externalClis.startLogin()}
      >
        {cli.login?.status === "failed" ? copy.retry : copy.signIn}
      </Button>
    </ButtonContainer>
  );
}

export function ExternalCliActions({
  cli,
  externalClis,
}: {
  cli: ExternalCli;
  externalClis: ReturnType<typeof useExternalClis>;
}) {
  const copy = appCopy.settings.mySubscriptions;
  const recheckButton = (
    <Button
      size="sm"
      variant="outline"
      disabled={externalClis.busy}
      onClick={() => void externalClis.refresh()}
    >
      {copy.recheck}
    </Button>
  );

  if (cli.status === "not_installed") {
    const guideUrl = INSTALL_GUIDE_URLS[cli.id];
    return (
      <ButtonContainer size="sm" justify="end">
        {recheckButton}
        {guideUrl && (
          <Button size="sm" onClick={() => openExternalSignIn(guideUrl)}>
            {copy.installGuide}
          </Button>
        )}
      </ButtonContainer>
    );
  }
  if (cli.status === "update_required") {
    const updateCommand = UPDATE_COMMANDS[cli.id];
    return (
      <ButtonContainer size="sm" justify="end">
        {updateCommand && <CommandCopy command={updateCommand} />}
        {recheckButton}
      </ButtonContainer>
    );
  }
  if (cli.status === "unknown") {
    return <ButtonContainer size="sm" justify="end">{recheckButton}</ButtonContainer>;
  }
  if (cli.status !== "signed_out") return null;
  return <SignedOutCliActions cli={cli} externalClis={externalClis} recheckButton={recheckButton} />;
}
