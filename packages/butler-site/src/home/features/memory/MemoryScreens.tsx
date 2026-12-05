// The app's own UI on the memory page, outside the app. Two sections of 설정 → 기억,
// each built from the app's design-system blocks the way the app's component builds it, with the app's Korean
// strings (butler-i18n ko.ts, settings.memory.* and settings.pageSections.*); nothing here is drawn by the site.
//   rules  "지침" (MemorySettings → InstructionsContent: MemoryFacts, then one InstructionRow per rule:
//          ExpandableText with its scope and expiry as the caption, and the row's own delete button)
//   chat   "대화 기억" (ChatMemoryBody: 저장 공간 with its facts card and 공간 정리, then 대화 기억 지우기 with 초기화).
//          The section's first field in the app, 회상 방식, is left out here.
//   import  설정 → 개인화의 "다른 AI에서 가져오기" with 기억 가져오기 open (origin/main AgentImportSection →
//          PersonalizationProfileMigration: the row with 닫기, 가져오기 프롬프트 (the real prompt, read-only, 8 rows)
//          with 프롬프트 복사, 가져온 프로필 내용 with 프로필 가져오기). The section's description and its detected-tool
//          rows (지침·MCP imports) are left out here.
//   nightly 설정 → 기억의 "기억 정리" (origin/main ConsolidationFields: 실행 시간 with the TimePicker at its 04:00
//          default, 직접 실행 with 지금 실행 and the last-run line). The section's description and its model and
//          reasoning selects are left out here.
import "@/butler-ds/tokens.css";
import { Button, ExpandableText, IconButton, Inline, ListRow, MetaList, Separator, SettingsActionField, SettingsField, SettingsFieldGroup, SettingsSection, Sparkles, Stack, SurfacePanel, Textarea, TimePicker, Trash2, Typo } from "@/butler-ds";
import { Fragment, useState } from "react";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { Guard } from "../../round22/Guard";
import { IMPORT_PROMPT } from "./importPrompt";
import { L } from "../../lang";

const nothing = () => undefined;

// pageSections.instructions / pageSectionDescriptions.instructions; memory.allChats, memory.expiresInDays, common.delete.
const RULES = {
  title: L("지침", "Instructions"), description: L("채팅에서 추가하고 고칩니다.", "Add or change these in chat."), remove: L("삭제", "Delete"),
  facts: [{ label: L("지침", "Instruction"), value: "3" }, { label: L("변경", "Change"), value: L("2시간 전", "2 hours ago") }],
  rows: [
    { id: "a", meta: L("모든 채팅", "All chats"), text: L("답은 결론부터 말하고, 근거는 그 아래에 짧게 정리해 줘.", "Lead with the conclusion, then sum up the reasons briefly below it.") },
    { id: "b", meta: L("모바일 앱", "Mobile app"), text: L("커밋 메시지는 영어로 쓰고, 변경 이유를 한 줄로 남겨 줘.", "Write commit messages in English, with one line on why the change was made.") },
    { id: "c", meta: L("모든 채팅 · 5일 후 만료", "All chats · Expires in 5 days"), text: L("이번 주 보고서는 표로 정리해 줘.", "Lay out this week's report as a table.") },
  ],
};

// pageSections.chatMemory / pageSectionDescriptions.chatMemory; memory.storageLabel, freeSpaceDescription, freeSpace,
// resetChatLabel, resetChatDescription, reset; memory.facts.* (chats, size, updated, canFree).
const CHAT = {
  title: L("대화 기억", "Chat memory"), description: L("대화에서 버틀러가 스스로 기억한 내용입니다. 프로젝트 채팅도 포함합니다.", "What Butler has picked up from your chats, including project chats."),
  storage: L("저장 공간", "Storage"), storageHelp: L("쓰지 않는 옛 사본만 지웁니다. 기억은 그대로입니다.", "Deletes unused old copies. Memories stay."), free: L("공간 정리", "Free up space"),
  facts: [{ label: L("대화", "Conversations"), value: "128" }, { label: L("크기", "Size"), value: "14.2 MB" }, { label: L("변경", "Change"), value: L("3시간 전", "3 hours ago") }, { label: L("확보 가능", "Can free"), value: "2.1 MB" }],
  reset: L("대화 기억 지우기", "Erase chat memory"), resetHelp: L("채팅·지침·프로필은 남습니다. 되돌릴 수 없습니다.", "Chats, instructions and profile stay. Can't be undone."), resetButton: L("초기화", "Reset"),
};

// pageSections.agentImport; fields.profileMigrationImport / profileMigrationPrompt / profileMigrationDump;
// descriptions.profileMigration; placeholders.profileMigrationDump; actions.closeProfileMigration /
// copyMigrationPrompt / importProfileMigration.
const IMPORT = {
  section: L("다른 AI에서 가져오기", "Import from other AI tools"), title: L("기억 가져오기", "Import memory"), description: L("다른 AI 서비스의 기억을 옮깁니다", "Bring memory from another AI service"), close: L("닫기", "Close"),
  prompt: L("가져오기 프롬프트", "Import prompt"), copy: L("프롬프트 복사", "Copy prompt"),
  dump: L("가져온 프로필 내용", "Imported profile content"), placeholder: L("다른 AI가 돌려준 JSON 또는 요약 내용을 붙여넣으세요.", "Paste JSON or a summary returned by another AI."), run: L("프로필 가져오기", "Import profile"),
};

// pageSections.memoryCleanup; fields.consolidationTime, descriptions.consolidationTime; memory.pickTime, runNowLabel,
// runNowDescription, runNow, lastRun(when), today; the time as formatConsolidationTime writes it.
const NIGHTLY = {
  section: L("기억 정리", "Memory consolidation"), time: L("실행 시간", "Time"), timeNote: L("버틀러가 켜져 있을 때만 실행합니다.", "Runs only while Butler is on."), pick: L("시간 고르기", "Choose time"),
  run: L("직접 실행", "Run manually"), runNote: L("정한 시간을 기다리지 않고 지금 실행합니다.", "Runs now instead of waiting for the set time."), runNow: L("지금 실행", "Run now"), last: L("마지막 실행: 오늘 오전 4:00", "Last run: today, 4:00 AM"),
};

function ImportMemory() {
  const [dump, setDump] = useState("");
  return (
    <SettingsSection id="agent-import" kind="list" title={IMPORT.section}>
      <Stack align="row" cross="center" data-setting-id="profile-migration" gap="sm">
        <Stack.Item grow minWidth="0"><ListRow description={IMPORT.description} icon={<Sparkles size="md" />} title={IMPORT.title} /></Stack.Item>
        <Button aria-controls="profile-migration-fields" aria-expanded id="profile-migration-import" size="sm" type="button" variant="outline">{IMPORT.close}</Button>
      </Stack>
      <SettingsFieldGroup id="profile-migration-fields">
        <SettingsField
          control={<>
            <Textarea id="profile-migration-prompt" readOnly rows={8} value={IMPORT_PROMPT} />
            <Stack align="row" justify="end"><Button onClick={() => { void navigator.clipboard?.writeText(IMPORT_PROMPT); }} type="button" variant="outline">{IMPORT.copy}</Button></Stack>
          </>}
          controlWidth="full" id="profile-migration-prompt" label={IMPORT.prompt} settingId="profile-migration-prompt" />
        <SettingsField
          control={<>
            <Textarea id="profile-migration-dump" onChange={(event) => setDump(event.target.value)} placeholder={IMPORT.placeholder} rows={8} value={dump} />
            <Stack align="row" justify="end"><Button disabled={!dump.trim()} type="button">{IMPORT.run}</Button></Stack>
          </>}
          controlWidth="full" id="profile-migration-dump" label={IMPORT.dump} settingId="profile-migration-dump" />
      </SettingsFieldGroup>
    </SettingsSection>
  );
}

function Nightly() {
  const [time, setTime] = useState("04:00");
  return (
    <SettingsSection id="memory-cleanup" kind="form" title={NIGHTLY.section}>
      <SettingsField control={<TimePicker aria-label={NIGHTLY.time} locale={L("ko-KR", "en-US")} onValueChange={setTime} pickerLabel={NIGHTLY.pick} value={time} />}
        description={NIGHTLY.timeNote} label={NIGHTLY.time} settingId="consolidation-time" />
      <SettingsActionField action={<Button size="sm" type="button" variant="outline">{NIGHTLY.runNow}</Button>}
        description={<>{NIGHTLY.runNote}<br /><Typo.Caption as="span" role="status" tone="secondary"><Inline as="span" cross="start" wrap={false}>{NIGHTLY.last}</Inline></Typo.Caption></>}
        label={NIGHTLY.run} settingId="consolidation-run" />
    </SettingsSection>
  );
}

export function MemoryScreen({ kind }: { kind: "rules" | "chat" | "import" | "nightly" }) {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} f-app`} data-kind={kind}>
      <Guard>
        {kind === "import" ? <ImportMemory /> : kind === "nightly" ? <Nightly /> : kind === "rules" ? (
          <SettingsSection description={RULES.description} id="instructions" kind="form" title={RULES.title}>
            <MetaList items={RULES.facts} />
            <Stack gap="md">
              {RULES.rows.map((row, index) => (
                <Fragment key={row.id}>
                  {index > 0 && <Separator space="none" />}
                  <Stack align="row" cross="start" gap="md">
                    <Stack.Item grow minWidth="0"><ExpandableText collapsedLines={1} id={`instruction-text-${row.id}`} meta={row.meta}>{row.text}</ExpandableText></Stack.Item>
                    <IconButton aria-describedby={`instruction-text-${row.id}`} label={RULES.remove} onClick={nothing}><Trash2 size="md" /></IconButton>
                  </Stack>
                </Fragment>
              ))}
            </Stack>
          </SettingsSection>
        ) : (
          <SettingsSection description={CHAT.description} id="chat-memory" kind="form" title={CHAT.title}>
            <SettingsActionField action={<Button onClick={nothing} size="sm" type="button" variant="outline">{CHAT.free}</Button>} description={CHAT.storageHelp}
              details={<SurfacePanel elevation="subtle"><MetaList items={CHAT.facts} /></SurfacePanel>} label={CHAT.storage} settingId="free-space" />
            <SettingsActionField action={<Button onClick={nothing} size="sm" type="button" variant="outline">{CHAT.resetButton}</Button>} description={CHAT.resetHelp}
              label={CHAT.reset} settingId="reset-chat-memory" />
          </SettingsSection>
        )}
      </Guard>
    </div>
  );
}
