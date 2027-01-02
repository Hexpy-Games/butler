import { appCopy, useAppLocale } from "@/app/copy";
import { CheckCard, CheckCardList, FileText, Server } from "@/butler-ds";
import type { AgentImportSource } from "../settings/agentImportApi";
import { agentItems, type Choice } from "./agentItems";

export function AgentImportItems({ source, choice, busy, onInstructions, onServer, label, labelledBy }: {
  source: AgentImportSource; choice: Choice; busy: boolean;
  onInstructions: () => void; onServer: (name: string) => void;
  label?: string; labelledBy?: string;
}) {
  useAppLocale();
  const text = appCopy.firstRun.import;
  const alreadyImported = appCopy.settings.agentImport.sessions.alreadyImported;
  const items = agentItems(source);
  const fileReason = source.instructions_existing ? alreadyImported : items.instructions[0] ? undefined
    : source.instructions_error === "too_large" ? text.itemFileTooLarge
      : source.instructions_error ? text.itemFileUnreadable : text.itemFileEmpty;
  const file = items.instructions[0] ?? source.instructions_file ?? "";
  return (
    <CheckCardList label={label} aria-labelledby={labelledBy}>
      {file ? (
        <CheckCard data-agent-import-item="instructions" icon={<FileText size="md" />} title={text.itemInstructions}
          description={fileReason ? `${file} · ${fileReason}` : file}
          checked={!source.instructions_existing && Boolean(items.instructions[0]) && choice.instructions}
          disabled={busy || source.instructions_existing} disabledReason={fileReason} onCheckedChange={onInstructions} />
      ) : null}
      {items.servers.map((server) => {
        const detail = server.existing ? alreadyImported : server.needs_secret ? text.itemNeedsKey : undefined;
        return <CheckCard key={server.name} data-agent-import-item={server.name} icon={<Server size="md" />} title={server.name}
          description={detail ? `${text.itemServer} · ${detail}` : text.itemServer}
          checked={!server.existing && choice.servers.includes(server.name)} disabled={busy || server.existing}
          disabledReason={server.existing ? alreadyImported : undefined} onCheckedChange={() => onServer(server.name)} />;
      })}
    </CheckCardList>
  );
}
