// Round 17. 프로젝트: development work. A developer gives the goal (a login failure,
// through to the hotfix); 버틀러 drafts three 과제, the developer registers them, and on the board, among work in
// every honest state, 버틀러 picks up the first one. The same flow as the real app (draft card, 등록, receipt,
// board), composed from the app's own blocks.
import {
  Activity, Avatar, Box, Button, ButtonContainer, Card, Circle, DashboardHeader, Field, FieldTitle, Folder, Grid, History, IconButton, KanbanBoard, KanbanCard, KanbanDragScope, KanbanLane,
  LayoutDashboard, ListChecks, MarkdownContent, MessageRow, MessageSquarePlus, MoreHorizontal, Pencil, Plus, Section, SelectButton, Spinner, Stack, Tabs, TabsList, TabsTrigger, Tag, Typo, Wrench,
  type TagTone,
} from "@/butler-ds";
import { useRef, type ReactNode } from "react";
import { APP, PROJECT } from "./copy";
import { CAM_FOLLOW, at, boxOf, call, cam, clear, close, glide, hide, on, press, script, scroll, scrollTop, show, to, type, whole, type Ctx, type Framing, type Step } from "./engine";
import { ActivityHeader, ActivityStep, AnswerFoot, Chat, Composer, Cursor, Msg, SimFrame, StatusLine, Titlebar, WINDOW, useSim, type SimProps, Flow } from "./parts";
import { L } from "../lang";

const nothing = () => undefined;

/** The moments a pinned scene plays up to (ms), filled when the script is built: draft, board, doing, review, done, counted. */
export const PROJECT_MARKS: Record<string, number> = {};
/** Stacked states `k-0…`: shows one. */
const state = (k: string, index: number, count: number): Step => (ctx) => { for (let i = 0; i < count; i += 1) { if (i === index) ctx.el(`${k}-${i}`).dataset.live = ""; else delete ctx.el(`${k}-${i}`).dataset.live; } };
/** A slot's height (the place a card leaves or takes in a lane). */
/** Room at the start of a row (the working mark's place): the row narrows, so nothing is pushed out of the card. */
const lead = (key: string, px: number, ms = 420): Step => (ctx) => { const element = ctx.el(key); element.style.transition = ctx.instant ? "none" : `padding-left ${ms}ms cubic-bezier(0.22, 0.61, 0.2, 1)`; element.style.paddingLeft = `${px}px`; };
const tall = (key: string, height: (ctx: Ctx) => number, ms = 700): Step => (ctx) => { const element = ctx.el(key); element.style.transition = ctx.instant ? "none" : `height ${ms}ms cubic-bezier(0.22, 0.61, 0.2, 1)`; element.style.height = `${height(ctx)}px`; };

type LaneName = "planned" | "doing" | "review" | "done";
/** The camera on the board: the lanes from `from` to `to`, from their titles down (at least `share` of the window's width). */
const lanes = (from: LaneName, to: LaneName, share = 0.5): Framing => (ctx, lens) => {
  const a = boxOf(ctx, `n-${from}-0`), b = boxOf(ctx, `n-${to}-0`), lane = boxOf(ctx, "n-doing-0").x - boxOf(ctx, "n-planned-0").x;
  const left = Math.min(a.x, b.x) - 28, right = Math.max(a.x, b.x) + lane - 4;
  const width = Math.min(lens.width + 28, Math.max(right - left, lens.width * share)), height = width / lens.aspect;
  return { x: Math.min(lens.width + 14 - width, Math.max(-14, (left + right) / 2 - width / 2)), y: a.y - 44, width, height };
};

function projectScript(size: SimProps["size"]) {
  const typing = [...PROJECT.ask].length * 62;
  const { width, height } = WINDOW[size];
  // The first new 과제 is laid out in 진행 중; until 버틀러 picks it up it is held at the top of 예정, with the two
  // under it one place lower. Later it travels on to 검토 중 and 완료: the slot it leaves closes, the slot it takes
  // opens. Measured once here, moved with transforms (the slots with their height).
  const move = { card: 0, step: 0, review: { x: 0, y: 0 }, done: { x: 0, y: 0 } };
  const hold: Step = (ctx) => {
    for (const key of ["slot-review", "slot-done"]) { ctx.el(key).style.transition = "none"; ctx.el(key).style.height = "0px"; }
    ctx.el("mv-a").style.transition = "none"; ctx.el("mv-a").style.height = "";
    const picked = boxOf(ctx, "mv-a"), first = boxOf(ctx, "mv-b"), second = boxOf(ctx, "mv-c"), review = boxOf(ctx, "slot-review"), done = boxOf(ctx, "slot-done");
    const step = second.y - first.y;
    move.card = picked.height;
    move.review = { x: review.x - picked.x, y: review.y - picked.y };
    move.done = { x: done.x - picked.x, y: done.y - picked.y };
    // Until it is picked up the card takes no room in 진행 중; the place it holds in 예정 is the spacer's.
    ctx.el("mv-a").style.height = "0px";
    ctx.el("pick-title").style.transition = "none"; ctx.el("pick-title").style.paddingLeft = "0px";
    ctx.el("spacer").style.transition = "none"; ctx.el("spacer").style.height = `${step}px`;
    move.step = step;
    to("mv-a", first.x - picked.x, first.y - picked.y, 0)(ctx);
    for (const key of ["mv-b", "mv-c", "mv-new"]) to(key, 0, step, 0)(ctx);
    for (const [key, count] of [["n-planned", 2], ["n-doing", 3], ["n-review", 3], ["n-done", 2], ["note", 3], ["plan-note", 2]] as const) state(key, 0, count)(ctx);
  };
  const mark = (name: string, at: number) => { PROJECT_MARKS[name] = at; };
  let play = script()
    // A new conversation fills from the top, as in the app.
    .go(scrollTop("u", 0, 14), glide("cursor", at(width * 0.8, height * 0.9), 0), hold, cam(whole(), 0)).wait(500)
    // The camera (round 44, on a stage only; every camera step is set off the clock, so the marks keep their times).
    .after(-300, cam(close("composer", 0.5), 800))
    // 1. The goal, the way a developer would say it.
    .go(show("ph"), show("send"), type("ask", 62)).wait(typing + 240)
    .go(press("sendbtn"), clear("ask"), hide("ph"), hide("send"), show("u")).after(300, cam(close("u", 0.6), 1000)).wait(720);
  mark("asked", play.now);
  // 버틀러 works: the turn's activity record, live (header, current step, status line).
  play = play.go(show("a")).after(500, cam(close(["u", "a"], 0.6), 700, CAM_FOLLOW)).wait(1250)
    // 2. 버틀러's draft: three 과제, each with what it will do. Read from the top, then down to the buttons.
    .go(show("hl", "hd", "lv", "an"), cam(close("a", 0.6), 900, CAM_FOLLOW)).flow("pl", PROJECT.lead).wait(1300)
    .go(scroll("a", 1000), cam(close("add", 0.6), 1100), show("cursor"), glide("cursor", on("add"), 1100)).wait(1500);
  mark("draft", play.now);
  // 3. Registered.
  play = play.go(press("add")).wait(300)
    .go(show("draft"), show("receipt"), scroll("receipt", 620, 6), cam(close("receipt", 0.6), 900), glide("cursor", on("open", 0.5, 2.2), 700)).wait(1300)
    .go(glide("cursor", on("open"), 560)).wait(700)
    .go(press("open")).wait(300);
  mark("open", play.now);
  // 4. On the board, among work in every honest state. In the smaller window the board is scrolled down to its lanes.
  play = play.go(show("t-chat"), show("t-board"), show("board"), show("ph"), show("ph-board"), hide("cursor"), to("board-in", 0, size === "desktop" ? -172 : 0, 0), cam(whole(), 1000))
    .after(320, show("new-0")).after(470, show("new-1")).after(620, show("new-2")).wait(1500);
  mark("board", play.now);
  // 5. 버틀러 picks up the first one: 예정 → 진행 중.
  play = play.after(300, cam(lanes("planned", "doing"), 1100)).wait(1500)
    // Both lanes follow the card as it moves: 예정 closes and 진행 중 opens over the same time (owner 2026-12-05).
    .go(to("mv-a", 0, 0, 900), to("mv-b", 0, 0, 700), to("mv-c", 0, 0, 700), to("mv-new", 0, 0, 700), tall("spacer", () => 0), tall("mv-a", () => move.card), lead("pick-title", 24), show("running"), state("n-planned", 1, 2), state("n-doing", 1, 3), state("note", 1, 3)).wait(980).stillHere().wait(600);
  mark("doing", play.now);
  // 6. It reports the result: 진행 중 → 검토 중. The working mark goes, the work count is full.
  play = play.after(3000, cam(lanes("doing", "review"), 1100)).wait(4200)
    .go(call((ctx) => to("mv-a", move.review.x, move.review.y, 900)(ctx)), tall("slot-review", () => move.card), tall("mv-a", () => 0), hide("running"), lead("pick-title", 0), state("n-doing", 2, 3), state("n-review", 1, 3), state("note", 2, 3)).wait(1500);
  mark("review", play.now);
  // 7. Accepted: 검토 중 → 완료, and the plan counts one more done.
  play = play.after(1500, cam(lanes("review", "done", 0.62), 1100)).wait(2600)
    .go(call((ctx) => to("mv-a", move.done.x, move.done.y, 900)(ctx)), tall("slot-done", () => move.card), tall("slot-review", () => 0), state("n-review", 2, 3), state("n-done", 1, 2)).wait(1400);
  mark("done", play.now);
  play = play.go(state("plan-note", 1, 2), show("plan-pulse"), cam(whole(), 1100)).wait(1600);
  mark("counted", play.now);
  return play.wait(2600).end();
}

function EpicTile({ title }: { title: string }) {
  return (
    <KanbanCard itemId={title} label={title} onOpen={nothing}>
      <Stack gap="sm">
        <Typo.Body minWidth="0" shrink truncate>{title}</Typo.Body>
        <Tag icon={<Circle size="sm" />} tone="neutral">{PROJECT.planned}</Tag>
      </Stack>
    </KanbanCard>
  );
}

interface CardData { title: string; who: string; self?: boolean; tags: readonly (readonly [string, string])[] }
/** A 과제 card as the app's EpicCard draws it: the working mark, the title, its assignee; its tags; its place in the plan and its work count. `late`: the working mark arrives later (the title makes room for it then). */
function BoardCard({ card, note, running, late }: { card: CardData; note: ReactNode; running?: ReactNode; late?: boolean }) {
  const avatar = <Stack shrink={false}><Avatar decorative name={card.who} size="xs" tone={card.self ? "self" : "other"} /></Stack>;
  const title = <Typo.Body minWidth="0" shrink truncate>{card.title}</Typo.Body>;
  return (
    <KanbanCard itemId={card.title} label={card.title} onOpen={nothing}>
      <Stack gap="sm">
        {late ? <div className="n-late">{running}<div className="n-late-row" data-k="pick-title">{title}{avatar}</div></div>
          : <Stack align="row" cross="center" gap="sm">{running}{title}{avatar}</Stack>}
        <Stack align="row" gap="xs" wrap>{card.tags.map(([name, tone]) => <Tag key={name} size="sm" tone={tone as TagTone}>{name}</Tag>)}</Stack>
        <Typo.Caption numeric="tabular" tone="secondary">{note}</Typo.Caption>
      </Stack>
    </KanbanCard>
  );
}
const working = <Stack shrink={false}><Spinner size={16} /></Stack>;
/** One place, several states stacked and cross-faded (`k-0…`). */
function States({ k, values }: { k: string; values: readonly string[] }) {
  return <span className="n-stack">{values.map((value, index) => <span className="n-fade" data-k={`${k}-${index}`} key={index}>{value}</span>)}</span>;
}

function Board() {
  const [planned, doing, review, blocked, done] = PROJECT.lanes;
  const lane = (title: ReactNode, name: string, children: ReactNode) => <Box key={name}><KanbanLane height="content" label={name} laneId={name} title={title}>{children}</KanbanLane></Box>;
  const cards = (list: readonly (CardData & { note: string })[], run = false) => list.map((card) => <BoardCard card={card} key={card.title} note={card.note} running={run ? working : undefined} />);
  const counts = (name: string, values: number[]) => values.map((value) => `${name} · ${value}`);
  const icons = [<LayoutDashboard key="0" />, <ListChecks key="1" />, <Folder key="2" />, <History key="3" />, <Activity key="4" />];
  return (
    <div className="n-board n-fade" data-k="board">
      <div data-k="board-in" data-mv=""><Stack gap="lg">
        <DashboardHeader action={<ButtonContainer size="default"><Button tabIndex={-1} type="button" variant="outline"><MessageSquarePlus size="md" /> {PROJECT.newChat}</Button><IconButton label={L("더 보기", "More")} tabIndex={-1}><MoreHorizontal size="sm" /></IconButton></ButtonContainer>} title={PROJECT.project} />
        <Stack align="row" cross="start" gap="sm"><Typo.Body alignWith="control" grow minWidth="0" tone="secondary">{PROJECT.description}</Typo.Body><IconButton label={L("고치기", "Edit")} tabIndex={-1}><Pencil /></IconButton></Stack>
        <Tabs gap="2xl" value="1">
          <TabsList variant="line">{PROJECT.tabs.map((name, index) => <TabsTrigger key={name} tabIndex={-1} value={String(index)}>{icons[index]}{name}</TabsTrigger>)}</TabsList>
        </Tabs>
        <Stack align="row" cross="center" gap="sm" justify="between">
          <Stack align="row" cross="center" gap="sm"><SelectButton size="sm" tabIndex={-1}>{PROJECT.plan}</SelectButton><SelectButton size="sm" tabIndex={-1}>{PROJECT.tagFilter}</SelectButton></Stack>
          <ButtonContainer justify="end" size="sm"><Button size="sm" tabIndex={-1} variant="outline"><Plus size="sm" />{PROJECT.newEpic}</Button><Button size="sm" tabIndex={-1}><Plus size="sm" />{PROJECT.newPlan}</Button></ButtonContainer>
        </Stack>
        <Section actions={<ButtonContainer size="sm"><IconButton label={L("고치기", "Edit")} tabIndex={-1}><Pencil size="sm" /></IconButton></ButtonContainer>}
          title={<Stack align="row" cross="baseline" gap="sm" wrap><Typo.H3 as="span">{PROJECT.plan}</Typo.H3><span className="n-plan-note" data-k="plan-pulse"><Typo.Caption tone="secondary"><States k="plan-note" values={PROJECT.planNotes} /></Typo.Caption></span></Stack>}>
          <Grid columns="1">
            <KanbanDragScope onMove={nothing}>
              <KanbanBoard scroll>
                {lane(<States k="n-planned" values={counts(planned!, [3, 2])} />, planned!, (
                  <>
                    {PROJECT.waiting.map((card, index) => <div data-k={index === 0 ? "mv-b" : "mv-c"} data-mv="" key={card.title}><div className="n-rise" data-k={`new-${index + 1}`}><BoardCard card={card} note={card.note} /></div></div>)}
                    <div data-k="mv-new" data-mv=""><Button size="xs" tabIndex={-1} variant="borderless"><Plus size="xs" />{PROJECT.newEpic}</Button></div>
                    <div aria-hidden="true" data-k="spacer" />
                  </>
                ))}
                {lane(<States k="n-doing" values={counts(doing!, [1, 2, 1])} />, doing!, (
                  <>
                    {cards(PROJECT.doing, true)}
                    <div className="n-lift" data-k="mv-a" data-mv="">
                      <div className="n-rise" data-k="new-0">
                        <BoardCard card={PROJECT.picked} late note={<States k="note" values={PROJECT.picked.notes} />} running={<span className="n-fade n-run" data-k="running">{working}</span>} />
                      </div>
                    </div>
                  </>
                ))}
                {lane(<States k="n-review" values={counts(review!, [1, 2, 1])} />, review!, <>{cards(PROJECT.review)}<div aria-hidden="true" className="n-slot" data-k="slot-review" /></>)}
                {lane(`${blocked} · ${PROJECT.blocked.length}`, blocked!, cards(PROJECT.blocked))}
                {lane(<States k="n-done" values={counts(done!, [1, 2])} />, done!, <>{cards(PROJECT.done)}<div aria-hidden="true" className="n-slot" data-k="slot-done" /></>)}
              </KanbanBoard>
            </KanbanDragScope>
          </Grid>
        </Section>
      </Stack></div>
    </div>
  );
}

export function ProjectSim(props: SimProps) {
  const root = useRef<HTMLDivElement | null>(null);
  useSim(root, () => projectScript(props.size), props);
  return (
    <SimFrame camera={props.camera} simRef={root} size={props.size}>
      <Titlebar titles={[{ k: "t-chat", text: PROJECT.chatTitle }, { k: "t-board", text: PROJECT.boardTitle }]} />
      <Chat composer={<Composer later={{ k: "ph-board", text: PROJECT.composer }} lines={[{ k: "ask", text: PROJECT.ask }]} size={props.size} />} over={<Board />}>
        <Msg k="u" side="user"><MessageRow role="user">{PROJECT.ask}</MessageRow></Msg>
        <Msg k="a">
          <MessageRow role="assistant">
            <Stack gap="xs">
              <ActivityHeader />
              <div className="n-swap">
                <div className="n-out" data-k="lv">
                  <ActivityStep meta={PROJECT.step.meta} title={PROJECT.step.title} tools={[{ id: "t", icon: <Wrench size="md" />, title: PROJECT.step.tool, summaryLabel: PROJECT.step.tool }]} />
                  <div className="n-status"><StatusLine label={APP.working} /></div>
                </div>
                <div className="n-fade" data-k="an">
                  <Stack gap="md">
                    <MarkdownContent><p><Flow k="pl" text={PROJECT.lead} /></p></MarkdownContent>
                    <div className="n-swap">
                      <div className="n-out" data-k="draft">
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
                              <span data-k="add"><Button size="sm" tabIndex={-1}>{PROJECT.add}</Button></span>
                            </ButtonContainer>
                          </Stack>
                        </Card>
                        <AnswerFoot text={PROJECT.lead} time={PROJECT.time} worked={PROJECT.worked} />
                      </div>
                      <div className="n-fade" data-k="receipt">
                        <Box border="hairline" padding="md" radius="panel" surface="muted">
                          <Section actions={<ButtonContainer justify="end" size="sm"><span data-k="open"><Button size="sm" tabIndex={-1} variant="outline">{PROJECT.open}</Button></span></ButtonContainer>} title={PROJECT.receipt}>
                            <Grid columns="auto-fill" cross="start" gap="sm">{PROJECT.drafts.map(([title]) => <EpicTile key={title} title={title!} />)}</Grid>
                          </Section>
                        </Box>
                        <AnswerFoot text={PROJECT.lead} time={PROJECT.time} worked={PROJECT.worked} />
                      </div>
                    </div>
                  </Stack>
                </div>
              </div>
            </Stack>
          </MessageRow>
        </Msg>
      </Chat>
      <Cursor />
    </SimFrame>
  );
}
