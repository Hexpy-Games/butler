// The app's own UI on /features/environments/, recreated from main d1fdd9b07c with the
// app's design-system blocks and its Korean copy (butler-i18n computers.ts, COMPUTERS_COPY["ko-KR"]). Nothing here is
// drawn by the site; the computer names and addresses are the app's own placeholders.
//   list      설정 → 실행 환경 (ComputersSection: SettingsSection kind=list, 컴퓨터 추가; ComputerRow: ListRow with Monitor,
//             name, address and status as meta, 편집 / 삭제)
//   form      컴퓨터 추가 dialog's content (ComputerAddDialog: the five fields, then 모델 with its hint), framed as a panel
//             since a dialog cannot open on a page
//   composer  a new chat's composer with 실행 위치 (ComposerLocationSelect in ComposerToolbar: after the access mode)
import "@/butler-ds/tokens.css";
import {
  Button, ButtonContainer, ComposerCard, ComposerCardTextarea, ComposerCardToolbar, ComposerCardToolbarSpacer, ComposerControl, ComposerSendButton,
  IconButton, Input, ListRow, Monitor, NativeSelect, NativeSelectOption, Plus, SettingsField, SettingsFieldGroup, SettingsSection, ShieldQuestion, Stack, SurfacePanel, Typo,
} from "@/butler-ds";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { Guard } from "../../round22/Guard";
import { L } from "../../lang";

const nothing = () => undefined;

// computers.* (ko-KR)
const COPY = {
  listTitle: L("추가한 컴퓨터", "Your computers"), description: L("여기서 시작한 대화를 다른 컴퓨터에서 실행합니다. SSH로 접속할 수 있으면 됩니다.", "Run conversations started here on another computer. It only needs SSH access."), add: L("컴퓨터 추가", "Add computer"),
  edit: L("편집", "Edit"), remove: L("삭제", "Delete"), connected: L("연결됨", "Connected"),
  form: {
    name: L("이름", "Name"), address: L("SSH 주소", "SSH address"), addressHint: L("~/.ssh/config의 별칭도 됩니다.", "An alias from ~/.ssh/config works too."), port: L("포트 (선택)", "Port (optional)"), keyFile: L("키 파일 (선택)", "Key file (optional)"),
    folder: L("작업 폴더", "Working folder"), folderHint: L("대화가 이 폴더에서 실행됩니다.", "Conversations run in this folder."), model: L("모델", "Model"),
  },
  models: [
    { value: "follow", label: L("이 기기와 같게", "Same as this device"), hint: L("연결할 때마다 이 기기의 기본 모델과 키를 보냅니다.", "Sends this device's default model and key each time it connects.") },
    { value: "key", label: L("다른 저장한 키", "Another saved key") },
    { value: "chatgpt", label: L("ChatGPT로 로그인 (이 컴퓨터 전용)", "Sign in with ChatGPT (this computer only)") },
    { value: "none", label: L("나중에", "Later") },
  ],
  cancel: L("취소", "Cancel"), submit: L("추가", "Add"), location: L("실행 위치", "Runs on"), placeholder: L("버틀러에게 무엇이든 물어보세요", "Ask Butler anything"), access: L("먼저 확인", "Ask first"),
};
// The app's own placeholders (computers.form.*.placeholder).
const SAMPLE = { name: L("작업실 iMac", "Studio iMac"), address: "user@192.0.2.12", port: "22", keyFile: "~/.ssh/id_ed25519", folder: "~/projects" };

export function EnvironmentScreen({ kind }: { kind: "list" | "form" | "composer" }) {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} f-app`} data-kind={`env-${kind}`}>
      <Guard>
        {kind === "list" ? (
          <SettingsSection actions={<Button size="sm" type="button" variant="outline">{COPY.add}</Button>} description={COPY.description} id="computers" kind="list" title={COPY.listTitle}>
            <Stack align="row" cross="center" gap="sm" wrap>
              <Stack.Item grow minWidth="0"><ListRow description={SAMPLE.address} icon={<Monitor size="md" />} meta={COPY.connected} title={SAMPLE.name} /></Stack.Item>
              <ButtonContainer size="sm"><Button size="sm" type="button" variant="outline">{COPY.edit}</Button><Button size="sm" type="button" variant="outline">{COPY.remove}</Button></ButtonContainer>
            </Stack>
          </SettingsSection>
        ) : kind === "form" ? (
          <SurfacePanel elevation="medium" radius="lg">
            <Stack gap="lg">
              <Typo.PanelTitle>{COPY.add}</Typo.PanelTitle>
              <SettingsFieldGroup>
                <SettingsField control={<Input readOnly value={SAMPLE.name} />} controlWidth="full" id="env-name" label={COPY.form.name} />
                <SettingsField control={<Input readOnly value={SAMPLE.address} />} controlWidth="full" description={COPY.form.addressHint} id="env-address" label={COPY.form.address} />
                <SettingsField control={<Input readOnly value={SAMPLE.folder} />} controlWidth="full" description={COPY.form.folderHint} id="env-folder" label={COPY.form.folder} />
                <SettingsField control={(
                  <NativeSelect aria-label={COPY.form.model} onChange={nothing} value="follow">
                    {COPY.models.map((model) => <NativeSelectOption key={model.value} value={model.value}>{model.label}</NativeSelectOption>)}
                  </NativeSelect>
                )} controlWidth="full" description={COPY.models[0]!.hint} id="env-model" label={COPY.form.model} />
              </SettingsFieldGroup>
              <ButtonContainer justify="end" size="sm"><Button size="sm" type="button" variant="outline">{COPY.cancel}</Button><Button size="sm" type="button">{COPY.submit}</Button></ButtonContainer>
            </Stack>
          </SurfacePanel>
        ) : (
          <ComposerCard onSubmit={(event) => event.preventDefault()}>
            <ComposerCardTextarea aria-label={COPY.placeholder} placeholder={COPY.placeholder} readOnly rows={1} tabIndex={-1} value="" />
            <ComposerCardToolbar>
              <IconButton label={L("추가 기능", "More options")} tabIndex={-1}><Plus size="md" /></IconButton>
              <ComposerControl compact="label" icon={<ShieldQuestion size="md" />} label={COPY.access} permissionTone="ask" tabIndex={-1} />
              <ComposerControl aria-label={COPY.location} icon={<Monitor size="sm" />} label={SAMPLE.name} tabIndex={-1} />
              <ComposerCardToolbarSpacer />
              <ComposerSendButton aria-label={L("전송", "Send")} disabled mode="send" tabIndex={-1} />
            </ComposerCardToolbar>
          </ComposerCard>
        )}
      </Guard>
    </div>
  );
}
