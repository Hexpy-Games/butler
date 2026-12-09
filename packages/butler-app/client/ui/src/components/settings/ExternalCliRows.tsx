import { appCopy, useAppLocale } from "@/app/copy";
import { providerLogoName } from "@/app/setupProviders";
import {
  Button,
  ButtonContainer,
  CopyButton,
  ListRow,
  ProviderLogo,
  Stack,
} from "@/butler-ds";
import type { ExternalCli } from "./externalClisApi";
import type { useExternalClis } from "./hooks/useExternalClis";

function rowDescription(cli: ExternalCli): string {
  const copy = appCopy.settings.mySubscriptions;
  if (cli.login?.status === "pending") return copy.pending;
  const statusText = cli.login?.status === "failed" ? copy.failed : copy.status[cli.status];
  return cli.version ? `${statusText} · ${copy.version(cli.version)}` : statusText;
}

function rowMeta(cli: ExternalCli): string | undefined {
  const copy = appCopy.settings.mySubscriptions;
  if (cli.id === "claude-subscription") return copy.claudePolicy;
  if (cli.id === "agy" && cli.status === "signed_out") return copy.agySignIn;
  return undefined;
}

function ExternalCliActions({
  cli,
  externalClis,
}: {
  cli: ExternalCli;
  externalClis: ReturnType<typeof useExternalClis>;
}) {
  const copy = appCopy.settings.mySubscriptions;
  if (!cli.can_sign_in || cli.status !== "signed_out") return null;

  if (cli.login?.status === "pending") {
    return (
      <ButtonContainer size="sm" justify="end">
        {cli.login.auth_url && (
          <CopyButton
            label={appCopy.chatgptSignIn.copy}
            copiedLabel={appCopy.chatgptSignIn.copied}
            text={cli.login.auth_url}
          />
        )}
        <Button
          size="sm"
          variant="outline"
          disabled={externalClis.busy}
          onClick={() => void externalClis.cancelLogin()}
        >
          {copy.cancel}
        </Button>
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

export function ExternalCliRows({
  externalClis,
}: {
  externalClis: ReturnType<typeof useExternalClis>;
}) {
  useAppLocale();
  return externalClis.clis.map((cli) => {
    const logo = providerLogoName(cli.id);
    return (
      <Stack key={cli.id} align="row" cross="center" gap="sm" wrap>
        <Stack grow minWidth="0">
          <ListRow
            icon={logo ? <ProviderLogo name={logo} /> : undefined}
            title={cli.label}
            description={rowDescription(cli)}
            meta={rowMeta(cli)}
          />
        </Stack>
        <ExternalCliActions cli={cli} externalClis={externalClis} />
      </Stack>
    );
  });
}
