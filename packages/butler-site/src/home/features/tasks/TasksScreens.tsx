// The app's own UI on /features/tasks/, outside the app. Each screen is built from the
// app's design-system blocks the way the app's component builds it, with the app's Korean strings (butler-i18n
// ko.ts); nothing here is drawn by the site.
//   schedules 예약 작업 화면의 목록 (AutomationsList: DashboardHeader + ListRow per schedule; the row's meta is
//             상태 · 주기 · 다음 실행 · 권한, its icon the access mode's; the page shell around it is left out)
//   proposal  대화에 온 예약 작업 제안 카드 (InitiatedPanels → Proposal: ComposerDecisionPanel, Clock3, the action
//             line conversation.initiated.action(...), then the noticed habit and settings.memory.patternDays/Count)
//   runs      예약 작업 상세의 실행 기록 (AutomationRuns → AutomationRunList; automations.runs.*, relativeAge)
import "@/butler-ds/tokens.css";
import { AutomationRunList, Button, ButtonContainer, Clock3, ComposerDecisionPanel, DashboardHeader, ListRow, Plus, ShieldEnergy, Stack } from "@/butler-ds";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { Guard } from "../../round22/Guard";
import { L } from "../../lang";

const nothing = () => undefined;

// automations.title / scheduledCount / new; each row: title, target chat, then on · frequency · next · access.
const SCHEDULES = {
  title: L("예약 작업", "Schedules"), count: L("예약된 프롬프트 3개", "3 scheduled prompts"), add: L("새 예약 작업", "New schedule"),
  rows: [
    { title: L("날씨와 뉴스 정리", "Weather and news roundup"), target: L("대화", "Chat"), meta: L("켜짐 · 매일 오전 8:00 · 다음: 11월 18일 오전 8:00 · 알아서 진행", "On · Daily 8:00 AM · Next: Nov 18, 8:00 AM · Auto") },
    { title: L("재입고 확인", "Restock check"), target: L("대화", "Chat"), meta: L("켜짐 · 30분마다 · 다음: 11월 17일 오후 2:30 · 알아서 진행", "On · Every 30 minutes · Next: Nov 17, 2:30 PM · Auto") },
    { title: L("오늘 한 일 정리", "What I did today"), target: L("대화", "Chat"), meta: L("켜짐 · 평일 오후 6:00 · 다음: 11월 17일 오후 6:00 · 알아서 진행", "On · Weekdays 6:00 PM · Next: Nov 17, 6:00 PM · Auto") },
  ],
};

const PROPOSAL = {
  action: L("예약 작업 · 평일 오전 9:00 · 환율 알려 주기 · 11월 18일부터 · 대화로 받아요", "Schedule · Weekdays 9:00 AM · Exchange rate update · From Nov 18 · In Chats"),
  habit: L("평일 아침마다 환율을 물어봄", "Asks for the exchange rate every weekday morning"), seen: L("최근 9일 · 6번", "Last 9 days · 6 times"),
  no: L("괜찮아요", "No thanks"), yes: L("좋아요", "Sounds good"),
};

// 실행 기록: the run's state in the app's words, then how long ago it started.
const RUNS = {
  title: L("실행 기록", "Runs"), empty: L("아직 실행 기록이 없습니다", "No runs yet"),
  items: [
    { id: "1", title: L("성공", "Success"), meta: L("2시간", "2h") },
    { id: "2", title: L("권한 필요", "Needs permission"), meta: L("1일", "1d") },
    { id: "3", title: L("성공", "Success"), meta: L("2일", "2d") },
    { id: "4", title: L("로그인 정보 꺼짐", "Sign-in info off"), meta: L("3일", "3d") },
  ],
};

export function TasksScreen({ kind }: { kind: "schedules" | "proposal" | "runs" }) {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} f-app`} data-kind={kind}>
      <Guard>
        {kind === "schedules" ? (
          <Stack gap="md">
            <DashboardHeader action={<Button type="button" variant="outline"><Plus size="md" /> {SCHEDULES.add}</Button>} meta={SCHEDULES.count} title={SCHEDULES.title} />
            <Stack gap="xs">
              {SCHEDULES.rows.map((row) => <ListRow description={row.target} icon={<ShieldEnergy size="md" />} key={row.title} meta={row.meta} title={row.title} />)}
            </Stack>
          </Stack>
        ) : kind === "proposal" ? (
          <ComposerDecisionPanel
            actions={(
              <ButtonContainer justify="end" size="sm">
                <Button size="sm" type="button" variant="secondary">{PROPOSAL.no}</Button>
                <Button size="sm" type="button">{PROPOSAL.yes}</Button>
              </ButtonContainer>
            )}
            details={[PROPOSAL.habit, PROPOSAL.seen]} icon={<Clock3 size="lg" />} onOpen={nothing} placement="conversation" title={PROPOSAL.action} />
        ) : (
          <AutomationRunList emptyLabel={RUNS.empty} runs={RUNS.items} title={RUNS.title} />
        )}
      </Guard>
    </div>
  );
}
