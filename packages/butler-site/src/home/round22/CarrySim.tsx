// Round 25. 브라우저, as the real app ran it (.proposal-shots/reference/carry-on-2):
// one question about a carry-on, the sidebar chat hands the site work to a work session, its card steps through the
// plan while 버틀러's tabs show beside the conversation (the browser area stays closed), and the answer comes back to
// the chat: the recorded text, streamed in the pieces it arrived in, the recorded table, and "작업 보기". Every
// string is the app's or the model's own; only the time is compressed. No permission was asked in the run.
import { ArtifactList, Button, ChevronRight, CopyButton, Eye, Globe2, IconButton, MessageFooter, MessageRow, MessageStatusRow, Stack, TabRail, Typo, type TabRailTab } from "@/butler-ds";
import { useRef, useState, useSyncExternalStore } from "react";
import { CARRY } from "./carry";
import { APP } from "./copy";
import { call, clear, follow, hide, press, script, scroll, scrollTop, show, type, type Step } from "./engine";
import { dataUrl } from "./pages";
import { Chat, Composer, SimFrame, StatusLine, Titlebar, useSim, type SimProps } from "./parts";
import { Foot, StreamText, TableBlock, Ticker, WorkCard, nothing, stage, store, streamPlan, ticking, type Store } from "./turn";

// ---------------------------------------------------------------------------------------------------------------
// The rail. The page frames are plain drawings (a bar, a heading, lines of text), not the airlines' own screens.
type Site = keyof typeof CARRY.tabs;
const sketch = (bar: string, kind: "help" | "banner" | "list") => {
  const lines = (x: number, y: number, widths: number[]) => widths.map((width, index) => `<rect x='${x}' y='${y + index * 14}' width='${width}' height='6' rx='3' fill='#d9dbe0'/>`).join("");
  const body = kind === "help"
    ? `<rect x='0' y='22' width='46' height='178' fill='#f1f2f4'/>${lines(64, 44, [120])}<rect x='64' y='62' width='200' height='26' rx='3' fill='#eef0f3'/>${lines(64, 100, [236, 220, 230, 180, 226, 200, 150])}`
    : kind === "banner"
      ? `<rect x='0' y='22' width='320' height='54' fill='#e9eef4'/>${lines(24, 92, [150])}${lines(24, 116, [272, 260, 268, 210])}<rect x='24' y='176' width='84' height='14' rx='7' fill='#d9dbe0'/>`
      : `${lines(24, 40, [130])}${[0, 1, 2, 3].map((row) => `<rect x='24' y='${62 + row * 34}' width='272' height='26' rx='4' fill='#f1f2f4'/>${lines(34, 72 + row * 34, [160])}`).join("")}`;
  return dataUrl(`<svg xmlns='http://www.w3.org/2000/svg' width='320' height='200' viewBox='0 0 320 200'><rect width='320' height='200' fill='#fff'/><rect width='320' height='22' fill='${bar}'/>${body}</svg>`);
};
const FRAME: Record<Site, string> = { ryanair: sketch("#2a3550", "help"), koreanair: sketch("#dfe9f3", "banner"), asiana: sketch("#ececee", "list") };
type RailState = readonly TabRailTab[];
const tab = (site: Site, busy: boolean): TabRailTab => ({ id: site, title: CARRY.tabs[site].title, shortTitle: CARRY.tabs[site].site, frame: FRAME[site], state: busy ? "busy" : "idle", stateLabel: busy ? CARRY.app.agentUsing : undefined, onOpen: nothing, onClose: nothing });
/** The rail at each moment, newest action first (the app's order); fixed arrays, so a repeated cue changes nothing. */
const RAIL = {
  none: [] as RailState,
  one: [tab("ryanair", true)],
  two: [tab("koreanair", true), tab("ryanair", true)],
  three: [tab("asiana", true), tab("koreanair", true), tab("ryanair", true)],
  idle: [tab("asiana", false), tab("koreanair", false), tab("ryanair", false)],
} as const;
const LABELS = { region: CARRY.app.region, close: CARRY.app.close, more: CARRY.app.more };

function Rail({ rail, still }: { rail: Store<RailState>; still: boolean }) {
  const tabs = useSyncExternalStore(rail.subscribe, rail.get);
  return <TabRail labels={LABELS} max={4} mode="full" reducedMotion={still} tabs={tabs} view="carry" />;
}

const PLAN = streamPlan(CARRY.deltas);
const ANSWER = CARRY.deltas.join("");

// ---------------------------------------------------------------------------------------------------------------
/** The moments a pinned scene plays up to (ms), filled when the script is built: card, tabs, steps, back. */
export const CARRY_MARKS: Record<string, number> = {};

function carryScript(rail: Store<RailState>) {
  const set = (state: RailState): Step => call(() => rail.set(state));
  const railed = (on: boolean): Step => (ctx) => { ctx.root.toggleAttribute("data-rail", on); };
  const typing = [...CARRY.ask].length * 50;
  let play = script()
    .go(set(RAIL.none), railed(false), scrollTop("u", 0, 14)).wait(400)
    // The question, typed and sent.
    .go(show("ph"), show("send"), type("ask", 50)).wait(typing + 300)
    .go(press("sendbtn"), clear("ask"), hide("ph"), hide("send"), show("u")).wait(500)
    .go(show("think")).wait(700)
    // The first turn writes nothing of its own: it hands the work over, and the work card appears.
    .go(hide("think"), show("g1", "g1.0"));
  play = ticking(play, "g1", 0, 1).wait(1500)
    .go(hide("g1", "g1.1"), show("c1")).wait(1000);
  CARRY_MARKS.card = play.now;
  play = play
    // The work session opens 버틀러's tabs; the card names what is being done now.
    .go(...stage(0, 1), railed(true), set(RAIL.one)).wait(1300)
    .go(set(RAIL.two)).wait(1300)
    .go(set(RAIL.three)).wait(900);
  CARRY_MARKS.tabs = play.now;
  play = play
    .go(...stage(1, 2)).wait(2000)
    .go(...stage(2, 3)).wait(1600)
    .go(set(RAIL.idle)).wait(900)
    .go(set(RAIL.none), railed(false), ...stage(3, 4)).wait(1100);
  CARRY_MARKS.steps = play.now;
  play = play
    // The result comes back to the chat as its answer: the table card first, then the text.
    .go(show("think")).wait(600)
    .go(hide("think"), show("c2", "g2", "g2.0"));
  play = ticking(play, "g2", 0, 6).wait(700)
    .go(show("tbl", "t.skel", "prep"), follow("c2", 420, 8)).wait(600);
  CARRY.table.rows.forEach((_, index) => { play = play.go(show(`t.row${index}`), follow("c2", 300, 8)).wait(380); });
  // The text arrives above the table: the view goes back up to where it starts, so it can be read as it comes.
  play = play.go(hide("t.skel"), scrollTop("c2", 600, 10)).wait(500);
  // A delta that only carries part of a link shows nothing yet; its time still passes.
  PLAN.cues.forEach((keys) => { play = (keys.length ? play.go(show(...keys), follow(keys[keys.length - 1]!, 200, 150)) : play).wait(100); });
  play = play.go(hide("g2", "prep"), show("art", "foot2", "done"), scroll("c2", 520, 8)).stillHere().wait(700);
  CARRY_MARKS.back = play.now;
  return play.wait(4900).end();
}

export function CarrySim(props: SimProps) {
  const root = useRef<HTMLDivElement | null>(null);
  const [rail] = useState(() => store<RailState>(RAIL.none));
  useSim(root, () => carryScript(rail), props);
  return (
    <SimFrame simRef={root} size={props.size}>
      <Titlebar titles={[{ text: CARRY.title }]} trailing={<IconButton label={CARRY.app.browser} pane="browser" tabIndex={-1}><Globe2 size="md" /></IconButton>} />
      <div className="n-carry">
        <Chat composer={<Composer bare lines={[{ k: "ask", text: CARRY.ask }]} size={props.size} />} over={<div className="n-rail"><Rail rail={rail} still={props.still} /></div>}>
          <div className="n-msg n-rise" data-k="u" data-side="user">
            <MessageRow footer={<MessageFooter><Typo.Text as="time" numeric="tabular">{CARRY.askTime}</Typo.Text><CopyButton copiedLabel={APP.copied} label={APP.copy} text={CARRY.ask} /></MessageFooter>} role="user">{CARRY.ask}</MessageRow>
          </div>
          <div className="n-msg n-swap">
            <div className="n-fade n-status" data-k="g1"><Ticker k="g1" seconds={2} /></div>
            <div className="n-rise" data-k="c1">
              <MessageRow role="assistant">
                <Stack gap="md">
                  <span><Button iconEnd={<ChevronRight size="sm" />} tabIndex={-1} text={APP.activityDone} type="button" variant="inline" /></span>
                  <WorkCard stages={CARRY.work.stages} title={CARRY.work.title} />
                </Stack>
                <Foot text={CARRY.work.title} time={CARRY.first.time} worked={CARRY.first.worked} />
              </MessageRow>
            </div>
          </div>
          <div className="n-msg n-rise" data-k="c2">
            <MessageRow role="assistant">
              <Stack gap="md">
                <StreamText plan={PLAN} />
                <div className="n-stream" data-k="tbl"><TableBlock columns={CARRY.table.columns} k="t" rows={CARRY.table.rows} title={CARRY.table.title} /></div>
                <div className="n-stream" data-k="g2"><div className="n-status"><Ticker k="g2" seconds={7} /></div></div>
                <div className="n-stream" data-k="art">
                  <ArtifactList aria-label={CARRY.app.artifacts} items={[{ id: "work", title: CARRY.work.title, description: CARRY.work.view, icon: <Eye size="lg" />, onOpen: nothing }]} />
                </div>
              </Stack>
              <div className="n-stream" data-k="foot2"><Foot text={ANSWER} time={CARRY.answer.time} worked={CARRY.answer.worked} /></div>
              <div className="n-stream" data-k="prep"><MessageStatusRow><StatusLine done label={CARRY.app.preparing} /></MessageStatusRow></div>
              <div className="n-stream" data-k="done"><MessageStatusRow><StatusLine done label={APP.answerDone} /></MessageStatusRow></div>
            </MessageRow>
          </div>
        </Chat>
      </div>
    </SimFrame>
  );
}
