// The app's own UI on the security page, outside the app. Each screen is built from
// the app's design-system blocks the way the app's component builds it, with the app's Korean strings
// (butler-i18n ko.ts); nothing here is drawn by the site.
//   vault    설정 → 보안의 "버틀러 금고" 섹션, 보호 중 (SettingsSection + SettingsField; butlerVault.name / protected / stored / kinds)
//   approval 대화 속 권한 카드 (ComposerAuthorityDecisionSurface: ComposerDecisionPanel, risk Tag, 거절 + SplitButton)
//   levels   입력창의 권한 메뉴 (AccessModeMenu → AccessModeOptions: OptionMenu in the popover's glass, compact width)
import "@/butler-ds/tokens.css";
import {
  Button, ButtonContainer, CheckList, ComposerDecisionPanel, Eye, Inline, McpServer, OptionMenu, OptionMenuItem, SettingsField, SettingsSection,
  ShieldCheck, ShieldEnergy, ShieldQuestion, SplitButton, Tag, TintedGlass, Typo,
} from "@/butler-ds";
import { useSiteTheme } from "../../ds/web/hooks/useSiteTheme";
import { Guard } from "../round22/Guard";
import { L } from "../lang";
import { dsClass } from "@/butler-ds/lib/internal";

const nothing = () => undefined;

const VAULT = { name: L("버틀러 금고", "Butler Vault"), state: L("사용자 데이터를 안전하게 보호하고 있어요", "Your data is protected."), stored: L("보관 중", "Stored"), kinds: L("API 키 2 · 사이트 로그인 5 · 카드 1", "2 API keys · 5 site logins · 1 card") };

// approvalRequest.useConnector(tool, server), risk.medium, interfaceDetails.deny / allowOnce / allowScope / allowConversation.
const APPROVAL = { eyebrow: L("권한", "Permission"), title: L("mail의 send 도구를 사용할까요?", "Use the send tool from mail?"), risk: L("위험 보통", "Medium risk"), deny: L("거절", "Deny"), allow: L("이번만 허용", "Allow once"), scope: L("허용 범위 선택", "Choose permission scope"), inChat: L("이 대화에서 계속 허용", "Always allow in this conversation") };

// permissions.* in the menu's own order (ACCESS_MODES): the recommended mode first, then least to most permissive.
const LEVELS = [
  { key: "auto", label: L("알아서 진행", "Auto"), description: L("위험한 작업만 확인", "Ask only for risky actions"), icon: <ShieldEnergy size="md" />, tone: "ask", recommended: true },
  { key: "read_only", label: L("읽기 전용", "Read-only"), description: L("파일 읽기만 가능", "Can only read files"), icon: <Eye size="md" />, tone: "read" },
  { key: "ask_first", label: L("모두 확인", "Ask every time"), description: L("모든 작업 전에 확인", "Ask before every action"), icon: <CheckList size="md" />, tone: "ask" },
  { key: "ask_except_reads", label: L("먼저 확인", "Ask first"), description: L("변경·명령 전에 확인", "Ask before changes and commands"), icon: <ShieldQuestion size="md" />, tone: "ask" },
  { key: "full_access", label: L("전체 권한", "Full access"), description: L("확인 없이 진행", "Never ask"), icon: <ShieldCheck size="md" />, tone: "full" },
] as const;
/** A new chat's mode on a fresh install (CHAT_ACCESS_FACTORY_DEFAULT). */
const SELECTED = "ask_except_reads";

export function SecurityScreen({ kind }: { kind: "vault" | "approval" | "levels" }) {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} f-app`} data-kind={kind}>
      <Guard>
        {kind === "vault" ? (
          <SettingsSection description={VAULT.state} id="butler-vault" kind="form" title={VAULT.name}>
            <SettingsField control={<Typo.Body>{VAULT.kinds}</Typo.Body>} id="butler-vault-stored" label={VAULT.stored} />
          </SettingsSection>
        ) : kind === "approval" ? (
          <ComposerDecisionPanel
            actions={(
              <ButtonContainer justify="end" size="sm">
                <Button size="sm" type="button" variant="secondary">{APPROVAL.deny}</Button>
                <SplitButton items={[{ key: "conversation", label: APPROVAL.inChat, onSelect: nothing }]} menuLabel={APPROVAL.scope} menuSide="top" onClick={nothing} size="sm" text={APPROVAL.allow} />
              </ButtonContainer>
            )}
            aside={<Tag tone="warning">{APPROVAL.risk}</Tag>} eyebrow={APPROVAL.eyebrow} icon={<McpServer aria-hidden="true" size="lg" />} literal onOpen={nothing} placement="conversation" title={APPROVAL.title} />
        ) : (
          <TintedGlass className={dsClass("f-menu")} data-glass="popover" padding="none" radius="popover">
            <OptionMenu title={APPROVAL.eyebrow}>
              {LEVELS.map((level) => (
                <OptionMenuItem
                  description={level.description}
                  descriptionPlacement="block"
                  icon={level.icon}
                  key={level.key}
                  label={"recommended" in level ? <Inline as="span" gap="xs" wrap={false}>{level.label}<Tag tone="accent">{L("권장", "Recommended")}</Tag></Inline> : level.label}
                  onClick={nothing}
                  permissionTone={level.tone}
                  selected={level.key === SELECTED}
                />
              ))}
            </OptionMenu>
          </TintedGlass>
        )}
      </Guard>
    </div>
  );
}
