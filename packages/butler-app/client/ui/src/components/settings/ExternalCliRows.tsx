import { appCopy, useAppLocale } from "@/app/copy";
import { providerLogoName } from "@/app/setupProviders";
import { ListRow, ProviderLogo, Stack } from "@/butler-ds";
import { ExternalCliActions } from "./ExternalCliActions";
import type { ExternalCli } from "./externalClisApi";
import type { useExternalClis } from "./hooks/useExternalClis";

function rowStatus(cli: ExternalCli): string {
  const copy = appCopy.settings.mySubscriptions;
  if (cli.login?.status === "pending") return copy.pending;
  const statusText = cli.login?.status === "failed" ? copy.failed : copy.status[cli.status];
  return cli.version ? `${statusText} · ${copy.version(cli.version)}` : statusText;
}

function rowNote(cli: ExternalCli): string | undefined {
  const copy = appCopy.settings.mySubscriptions;
  if (cli.status === "update_required") return copy.minVersion(cli.min_version);
  if (
    cli.id === "claude-subscription" &&
    (cli.login?.status === "pending" || cli.status === "signed_out" || cli.status === "ready")
  ) {
    return copy.claudePolicy;
  }
  if (cli.id === "agy" && cli.status === "signed_out") return copy.agySignIn;
  return undefined;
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
      <Stack
        key={cli.id}
        align="row"
        cross="center"
        gap="sm"
        wrap
        data-external-cli-id={cli.id}
      >
        <Stack grow minWidth="0">
          <ListRow
            icon={logo ? <ProviderLogo name={logo} /> : undefined}
            title={cli.label}
            description={rowNote(cli)}
            meta={rowStatus(cli)}
          />
        </Stack>
        <ExternalCliActions cli={cli} externalClis={externalClis} />
      </Stack>
    );
  });
}
