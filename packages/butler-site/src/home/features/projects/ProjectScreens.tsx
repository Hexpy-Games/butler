// The app's own UI on the projects page, outside the app. Nothing here is drawn by
// the site: each screen is the app's design-system blocks with the app's Korean strings (butler-i18n canon.ts and
// ko.ts composer.*), and the board is the main page's project simulation held at its last moment.
//   board  the project dashboard's 보드 with work in every lane (ProjectSim held at its end)
//   draft  버틀러's proposal in the conversation, before I register it (CanonProposalCard → Proposal: the draft
//          caption, where it will be registered, each 과제 with what it will do, the project, 취소 and 등록)
//   plan   the plan waiting for my decision (ComposerPlanDecisionSurface: 계획, the plan's title, 직접 입력 / 거절 / 수락)
//   order  세션 정보의 "진행 순서" with the first 과제 blocked (origin/main SessionSection, docked, around
//          StepOrderSection → StepSortableList: the blocked row's danger mark and 막힘, the held rows' step numbers
//          and 앞 과제가 막힘, each waiting row's menu; sessionInfo.order, canon.order.*). The 과제 are this page's
//          own three (round22 copy PROJECT.drafts); a blocked 과제 holds every later step (queue HOLD_SUCCESSORS).
import "@/butler-ds/tokens.css";
import { applyStepSortableEdit, Blocks, Box, Button, ButtonContainer, Card, CircleAlert, ComposerDecisionPanel, Field, FieldTitle, ListChecks, MarkdownContent, OverflowActionMenu, Play, Stack, StepSortableList, Tooltip, Trash2, Typo, type StepSortableChain, type StepSortableItem, type StepSortableRowContext } from "@/butler-ds";
import { useState } from "react";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { PROJECT } from "../../round22/copy";
import { Guard } from "../../round22/Guard";
import { ProjectSim } from "../../round22/ProjectSim";
import { useMedia } from "../../round22/site";
import "../../round22/sim.css";
import { L } from "../../lang";
import { dsClass } from "@/butler-ds/lib/internal";

const nothing = () => undefined;
// composer.plan / planInstruction / planReject / planAccept (ko.ts).
const PLAN = L({ eyebrow: "계획", title: "iOS 소셜 로그인 실패 수정 계획", instruction: "직접 입력", reject: "거절", accept: "수락" }, { eyebrow: "Plan", title: "Plan to fix the iOS social sign-in failure", instruction: "Enter manually", reject: "Deny", accept: "Accept" });

// sessionInfo.order (session-info.ts); canon.order.* (canon.ts): status.failed, heldBy, more, menu, startNow, unstack,
// remove, join, newStep, drag.*, deck.*.
const ORDER = L({
  title: "진행 순서", blocked: "막힘", heldBy: "앞 과제가 막힘", join: "함께 진행", newStep: "새 단계로",
  more: (count: number) => `외 ${count}건`, menu: (title: string) => `‘${title}’ 메뉴`, startNow: "지금 시작", unstack: "묶음 풀기", remove: "삭제",
  chain: "요청한 과제",
  drag: {
    instructions: "스페이스나 엔터로 들고, 위아래 화살표로 단계 사이나 단계 위로 옮긴 뒤 다시 스페이스나 엔터로 놓습니다. 취소하려면 Esc를 누릅니다.",
    roleDescription: "옮길 수 있는 과제",
    grip: (item: string) => `‘${item}’ 옮기기`,
    stack: (front: string, count: number) => `${front} 외 ${count - 1}건`,
    lifted: (item: string, chain: string, step: number) => `‘${item}’ 옮기는 중입니다. ${chain}, ${step}단계.`,
    newStep: (item: string, chain: string, step: number) => `‘${item}’: ${chain}의 새 ${step}단계.`,
    join: (item: string, chain: string, step: number) => `‘${item}’: ${chain} ${step}단계와 함께 진행.`,
    dropped: (item: string, chain: string, step: number) => `‘${item}’을(를) ${chain} ${step}단계로 옮겼습니다.`,
    cancelled: (item: string) => `‘${item}’ 옮기기를 취소했습니다.`,
    unchanged: (item: string) => `‘${item}’은(는) 그대로입니다.`,
  },
  deck: { expand: (count: number, front: string) => `${front} 외 ${count - 1}건, 펼치기`, fold: (item: string) => `${item}, 접기` },
}, {
  title: "Run order", blocked: "Blocked", heldBy: "Earlier Epic blocked", join: "Run together", newStep: "New step",
  more: (count: number) => `+${count} more`, menu: (title: string) => `${title} menu`, startNow: "Start now", unstack: "Unstack", remove: "Delete",
  chain: "Requested Epic",
  drag: {
    instructions: "Press Space or Enter to pick it up. Use the up and down arrow keys to move it between steps or onto a step to run it together, Space to drop it, Escape to cancel.",
    roleDescription: "draggable Epic",
    grip: (item: string) => `Move ${item}`,
    stack: (front: string, count: number) => `${front} and ${count - 1} more`,
    lifted: (item: string, chain: string, step: number) => `Picked up ${item}. ${chain}, step ${step}.`,
    newStep: (item: string, chain: string, step: number) => `${item}: new step ${step} in ${chain}.`,
    join: (item: string, chain: string, step: number) => `${item}: together with step ${step} in ${chain}.`,
    dropped: (item: string, chain: string, step: number) => `Dropped ${item} in ${chain}, step ${step}.`,
    cancelled: (item: string) => `Move of ${item} cancelled.`,
    unchanged: (item: string) => `${item} stays where it was.`,
  },
  deck: { expand: (count: number, front: string) => `${front} and ${count - 1} more. Show all.`, fold: (item: string) => `${item}. Stack the cards.` },
});

interface OrderItem extends StepSortableItem { blocked?: boolean }

// The first 과제 is running and held (the app shows it as 막힘, pinned in place); the later steps wait on it.
const ORDER_CHAINS: StepSortableChain<OrderItem>[] = [{
  id: "request", label: ORDER.chain,
  steps: PROJECT.drafts.map(([title], index) => [{ id: `epic-${index}`, label: title, blocked: index === 0, pinned: index === 0 }]),
}];

function Order() {
  const [chains, setChains] = useState(ORDER_CHAINS);
  const renderItem = (item: OrderItem, place: StepSortableRowContext) => ({
    marker: item.blocked ? <Typo.Text tone="danger"><CircleAlert size="md" /></Typo.Text> : <Typo.Label numeric="tabular" tone="tertiary">{place.stepNumber}</Typo.Label>,
    title: item.label,
    meta: item.blocked ? ORDER.blocked : undefined,
    more: place.count > 1 && !place.expanded ? ORDER.more(place.count - 1) : undefined,
    caption: place.lifted && place.outcome ? (place.outcome === "join" ? ORDER.join : ORDER.newStep) : item.blocked ? undefined : (
      <Tooltip align="start" label={ORDER.heldBy} side="bottom" wrap><Stack align="row" as="span" gap="xs"><Typo.Text truncate>{ORDER.heldBy}</Typo.Text></Stack></Tooltip>
    ),
    trailing: item.pinned ? undefined : (
      <OverflowActionMenu label={ORDER.menu(item.label)} items={[
        { icon: <Play size="sm" />, label: ORDER.startNow, onSelect: nothing },
        ...(place.count > 1 ? [{ icon: <Blocks size="sm" />, label: ORDER.unstack, onSelect: nothing }] : []),
        { icon: <Trash2 size="sm" />, label: ORDER.remove, variant: "destructive" as const, onSelect: nothing },
      ]} />
    ),
  });
  const count = chains.reduce((sum, chain) => sum + chain.steps.reduce((inner, step) => inner + step.length, 0), 0);
  return (
    <Card className={dsClass("f-order")} data-session-section="order" padding="none">
      <Box paddingX="lg" paddingY="sm">
        <Stack gap="sm">
          <Stack align="row" cross="center" gap="sm" justify="between">
            <Typo.Caption tone="secondary" weight="medium">{ORDER.title}</Typo.Caption>
            <Typo.Caption numeric="tabular" tone="secondary">{count}</Typo.Caption>
          </Stack>
          <StepSortableList chains={chains} deckLabels={ORDER.deck} labels={ORDER.drag} onEdit={(edit) => setChains((current) => applyStepSortableEdit(current, edit))} renderItem={renderItem} />
        </Stack>
      </Box>
    </Card>
  );
}

export function ProjectScreen({ kind }: { kind: "board" | "draft" | "plan" | "order" }) {
  const theme = useSiteTheme() ?? "light";
  const size = useMedia("(width <= 560px)") ? "phone" as const : "desktop" as const;
  if (kind === "board") {
    return (
      <div className={`theme-${theme} n-window s-window`} data-rest="" data-size={size}>
        <Guard><ProjectSim at={99000} bar={null} key={size} onEnded={nothing} playing={false} size={size} still /></Guard>
      </div>
    );
  }
  return (
    <div className={`theme-${theme} f-app`} data-kind={kind}>
      <Guard>
        {kind === "order" ? <Order /> : kind === "draft" ? (
          <Card radius="lg">
            <Stack gap="lg">
              <Stack gap="md">
                <Typo.Caption tone="tertiary">{PROJECT.draft}</Typo.Caption>
                <Typo.Caption>{PROJECT.target}</Typo.Caption>
                {PROJECT.drafts.map(([title, text]) => <Stack gap="sm" key={title}><Typo.PanelTitle wrap="anywhere">{title}</Typo.PanelTitle><MarkdownContent density="compact"><p>{text}</p></MarkdownContent></Stack>)}
              </Stack>
              <Field orientation="vertical"><FieldTitle>{PROJECT.projectLabel}</FieldTitle><Typo.Body wrap="anywhere">{PROJECT.project}</Typo.Body></Field>
              <ButtonContainer justify="end" size="sm">
                <Button size="sm" tabIndex={-1} variant="ghost">{PROJECT.cancel}</Button>
                <Button size="sm" tabIndex={-1}>{PROJECT.add}</Button>
              </ButtonContainer>
            </Stack>
          </Card>
        ) : (
          <ComposerDecisionPanel
            actions={(
              <ButtonContainer justify="end" size="sm">
                <Button size="sm" type="button" variant="outline">{PLAN.instruction}</Button>
                <Button size="sm" type="button" variant="secondary">{PLAN.reject}</Button>
                <Button size="sm" type="button">{PLAN.accept}</Button>
              </ButtonContainer>
            )}
            eyebrow={PLAN.eyebrow} icon={<ListChecks aria-hidden="true" size="lg" />} onOpen={nothing} placement="conversation" title={PLAN.title} />
        )}
      </Guard>
    </div>
  );
}
