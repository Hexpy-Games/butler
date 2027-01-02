import { appCopy, useAppLocale } from "@/app/copy";
import { Input, SegmentedControl, Stack } from "@/butler-ds";
import { useImportWizardStore } from "@/stores/importWizardStore";
import { SESSION_IMPORT_SOURCE, type SessionImportDays } from "../../settings/sessionImportApi";
import { SessionImportPicker } from "../../settings/SessionImportPicker";
import { StepActions, WizardError, WizardFrame, WizardLoading } from "./WizardFrame";

const ranges = [30, 90, 0] as const;

export function ChatsPage() {
  useAppLocale();
  const state = useImportWizardStore();
  const { wizard: text, sessions } = appCopy.settings.agentImport;
  const source = state.sources.find(source => source.key === SESSION_IMPORT_SOURCE);
  const { days, list, listState, search, picks } = state;
  const allImported = days === 0 && Boolean(list?.conversations.length && list.conversations.every(chat => chat.imported));
  return <WizardFrame title={text.chatsTitle} description={allImported ? text.allChatsImported : text.chatsBody(source?.name ?? "")}
    actions={<StepActions label={picks.size ? text.next : text.skip} />}>
    {!allImported && <>
      <Stack gap="sm">
        <SegmentedControl ariaLabel={sessions.period} value={String(days)} options={ranges.map(range => ({
          value: String(range), label: range ? sessions.days(range) : sessions.all,
        }))} onValueChange={value => state.setDays(Number(value) as SessionImportDays)} />
        <Input type="search" value={search} aria-label={sessions.search} placeholder={sessions.search}
          onChange={event => state.setSearch(event.target.value)} />
      </Stack>
      {listState === "loading" && <WizardLoading />}
      {listState === "failed" && <WizardError message={text.chatsFailed} retry={() => void state.readList()} />}
      {list && <SessionImportPicker list={list} search={search} picks={picks} onPick={state.pickChats} />}
    </>}
  </WizardFrame>;
}
