// The app's own UI on /features/mobile/, recreated from main d1fdd9b07c.
//   settings  설정 → 휴대폰 및 기기 on the computer (DevicesSettings: 원격 접속 with 같은 네트워크에서 연결 and
//             어디서나 연결 + the Plus badge, 기기 연결 before a code is made, 연결된 기기 with 연결 끊기 / 모두 끊기),
//             built with the app's design-system blocks and settings.security.* copy
//   phone     the phone app's conversation (butler-mobile ConversationScreen: a sent bubble, the work line, the
//             approval card as the list's last row, the composer). React Native cannot render here, so it is rebuilt
//             in HTML from the app's own values (tokens.generated.json; mobile.chat.*, approvalRequest.*, interfaceDetails.*)
//             in mobile.css. Sample content: the command and project are the app's own example shapes.
//   notifications  the phone app's 설정 → 알림 (origin/main butler-mobile app/settings/notifications.tsx: SettingsScreen
//             titled 알림, a ListGroup with the 알림 허용 SwitchRow, then the 받을 알림 group with one SwitchRow per
//             kind). Rebuilt in HTML from the app's own values like the conversation (ListGroup, ListRow grouped: 20
//             inset, 16 + 24 + 16 rows, 17 title, 24 between groups, the divider from the text edge; UISwitch with
//             the accent track); mobile.settings.notifications / notificationsAllow / notificationsKindsTitle /
//             notificationKinds.*. The header's back control is the system's.
import "@/butler-ds/tokens.css";
import { Button, ListRow, SettingsField, SettingsSection, Stack, Switch, Typo } from "@/butler-ds";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { Guard } from "../../round22/Guard";
import "./mobile.css";
import { L } from "../../lang";

const nothing = () => undefined;

// settings.security.*, pageSections.*, butlerAccount.plans.plus
const SETTINGS = {
  remote: L("원격 접속", "Remote access"), lan: L("같은 네트워크에서 연결", "Connect on the same network"), lanNote: L("같은 네트워크의 기기에서 연결 코드를 입력해 접속합니다.", "Devices on your network enter the connection code to connect."),
  anywhere: L("어디서나 연결", "Connect from anywhere"), anywhereNote: L("버틀러 계정으로 어디서나 휴대폰과 연결합니다.", "Connects your phone through your Butler account, from anywhere."), plus: "Plus", connected: L("연결됨", "Connected"),
  pairing: L("기기 연결", "Pair device"), code: L("코드", "Code"), makeCode: L("코드 만들기", "Create code"),
  devices: L("연결된 기기", "Paired devices"), revokeAll: L("모두 끊기", "Disconnect all"), revoke: L("연결 끊기", "Disconnect"),
};
const DEVICE = { name: "iPhone", ip: "192.168.0.12", seen: L("3분 전", "3 minutes ago") };

function PlanBadge() {
  return <span className="m-badge">{SETTINGS.plus}</span>;
}

function Settings() {
  return (
    <Stack gap="lg">
      <SettingsSection id="remote-access" kind="form" title={SETTINGS.remote}>
        <SettingsField control={<Switch checked id="m-lan" onCheckedChange={nothing} />} description={SETTINGS.lanNote} id="m-lan" label={SETTINGS.lan} />
        <SettingsField afterControl={<Typo.Caption tone="success">{SETTINGS.connected}</Typo.Caption>} control={<Switch checked id="m-anywhere" onCheckedChange={nothing} />}
          description={SETTINGS.anywhereNote} id="m-anywhere" label={<>{SETTINGS.anywhere} <PlanBadge /></>} />
      </SettingsSection>
      <SettingsSection id="device-pairing" kind="form" title={SETTINGS.pairing}>
        <SettingsField control={<Button size="sm" type="button" variant="outline">{SETTINGS.makeCode}</Button>} controlWidth="full" id="m-code" label={SETTINGS.code} />
      </SettingsSection>
      <SettingsSection actions={<Button size="sm" type="button" variant="outline">{SETTINGS.revokeAll}</Button>} id="paired-devices" kind="list" title={SETTINGS.devices}>
        <Stack align="row" cross="center" gap="sm" wrap>
          <Stack.Item grow minWidth="0"><ListRow description={DEVICE.ip} icon={<PhoneIcon />} meta={DEVICE.seen} title={DEVICE.name} /></Stack.Item>
          <Button size="sm" type="button" variant="outline">{SETTINGS.revoke}</Button>
        </Stack>
      </SettingsSection>
    </Stack>
  );
}

/** Smartphone (lucide), the icon main's 연결된 기기 rows use; this DS build has no phone glyph. */
function PhoneIcon() {
  return <svg aria-hidden="true" fill="none" height="20" stroke="currentColor" strokeLinecap="round" strokeLinejoin="round" strokeWidth="1.6" viewBox="0 0 24 24" width="20"><rect height="20" rx="2" width="14" x="5" y="2" /><path d="M12 18h.01" /></svg>;
}

export function MobileScreen() {
  const theme = useSiteTheme() ?? "light";
  return <div className={`theme-${theme} f-app`} data-kind="mobile-settings"><Guard><Settings /></Guard></div>;
}
