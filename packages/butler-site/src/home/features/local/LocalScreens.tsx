// The app's own UI on /features/local/, outside the app. Each screen is built from the
// app's design-system blocks the way the app's component builds it, with the app's Korean strings (butler-i18n
// ko.ts); nothing here is drawn by the site.
//   edit  대화 속 권한 카드, 파일 수정 (ComposerAuthorityDecisionSurface: ComposerDecisionPanel, Folder icon for
//         edit_files, risk Tag, 거절 + SplitButton; approvalRequest.editFiles(count, workspace), risk.medium)
//   reset 설정 → 일반의 "전체 초기화" 섹션 (FullResetSection on main d1fdd9b07c: SettingsField 모든 데이터 지우기 with its
//         description and the destructive 초기화 button; settings.pageSections.fullReset, settings.fullReset.*)
//   stay  설정 → 일반의 "앱 동작" 섹션 (GeneralSettings: SettingsSection + SettingsSwitch → SettingsField + Switch;
//         settings.fields.desktopTray and its description, automations.startAtLogin)
import "@/butler-ds/tokens.css";
import { Button, ButtonContainer, ComposerDecisionPanel, Folder, SettingsField, SettingsSection, SplitButton, Switch, Tag } from "@/butler-ds";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { Guard } from "../../round22/Guard";
import { L } from "../../lang";

const nothing = () => undefined;

// An in-folder file edit asks at medium risk; the lines under the title are the files, relative to the work folder.
const EDIT = {
  eyebrow: L("권한", "Permission"), title: L("'이사 견적'의 파일 2개를 수정할까요?", "Edit 2 files in 'Moving quotes'?"), files: [L("견적 비교.md", "Quote comparison.md"), L("확인할 것.md", "To check.md")], risk: L("위험 보통", "Medium risk"),
  deny: L("거절", "Deny"), allow: L("이번만 허용", "Allow once"), scope: L("허용 범위 선택", "Choose permission scope"), inChat: L("이 대화에서 계속 허용", "Always allow in this conversation"),
};

const RESET = { section: L("전체 초기화", "Reset everything"), label: L("모든 데이터 지우기", "Erase all data"), note: L("채팅부터 기억까지 모두 지우고 처음부터 시작합니다.", "Erase everything, from chats to memory, and start fresh."), action: L("초기화", "Reset") };

const STAY = {
  section: L("앱 동작", "App behavior"),
  tray: L("창을 닫아도 앱 아이콘 표시", "Keep app available after closing the window"),
  trayNote: L("켜면 창을 닫아도 앱이 계속 실행되며, 메뉴에서 새 대화와 최근 대화를 열 수 있습니다.", "Keep the app running when its window is closed. Its menu provides quick access to new and recent chats."),
  login: L("로그인 시 시작", "Start at login"),
};

export function LocalScreen({ kind }: { kind: "edit" | "stay" | "reset" }) {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} f-app`} data-kind={kind}>
      <Guard>
        {kind === "edit" ? (
          <ComposerDecisionPanel
            actions={(
              <ButtonContainer justify="end" size="sm">
                <Button size="sm" type="button" variant="secondary">{EDIT.deny}</Button>
                <SplitButton items={[{ key: "conversation", label: EDIT.inChat, onSelect: nothing }]} menuLabel={EDIT.scope} menuSide="top" onClick={nothing} size="sm" text={EDIT.allow} />
              </ButtonContainer>
            )}
            aside={<Tag tone="warning">{EDIT.risk}</Tag>} details={EDIT.files} eyebrow={EDIT.eyebrow} icon={<Folder aria-hidden="true" size="lg" />} literal onOpen={nothing} placement="conversation" title={EDIT.title} />
        ) : kind === "reset" ? (
          <SettingsSection id="full-reset" kind="form" title={RESET.section}>
            <SettingsField control={<Button size="sm" type="button" variant="destructive">{RESET.action}</Button>} description={RESET.note} id="f-local-reset" label={RESET.label} />
          </SettingsSection>
        ) : (
          <SettingsSection id="app-behavior" kind="form" title={STAY.section}>
            <SettingsField control={<Switch aria-describedby="f-local-tray-note" checked id="f-local-tray" onCheckedChange={nothing} />} description={STAY.trayNote} descriptionId="f-local-tray-note" id="f-local-tray" label={STAY.tray} />
            <SettingsField control={<Switch checked id="f-local-login" onCheckedChange={nothing} />} id="f-local-login" label={STAY.login} />
          </SettingsSection>
        )}
      </Guard>
    </div>
  );
}
