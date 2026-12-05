// The browser section's scene (see recipe.ts for what is the run's and what is not).
// The request goes in; 버틀러 asks how many will eat with the app's question card; "4명" is picked and stays as the
// answered card; the chat hands the site work to a work session, whose card steps through the plan while 버틀러's
// tabs show beside the conversation; the answer comes back: text, the two photo cards, the recipe, and the
// document and "작업 보기" rows. It ends with the document row pressed and the recipe open as a document beside the
// conversation (the app's DocumentEditor block). The tab frames are pictures of two invented pages, not real sites.
import "@/butler-ds/tokens.css";
import {
  ArtifactList, Button, ChevronRight, ComposerQuestionPanel, CopyButton, DocumentEditor, DocumentEditorHeader, DoneIconButton, Download, Eye, FileText, Globe2, History, IconButton, Inline, ItemCard, Library, MarkdownContent, MediaFrame, MessageSquare, X,
  MessageFooter, MessageRow, MessageStatusRow, QuestionAnswerCard, Stack, TabRail, Typo, documentEditorClasses, type TabRailTab,
} from "@/butler-ds";
import { useRef, useState, useSyncExternalStore } from "react";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { APP } from "../../round22/copy";
import { CAM_FOLLOW, across, anchor, at, call, cam, clear, close, follow, glide, hide, pane, press, script, scrollTop, show, type, under, whole, type Ctx, type Step } from "../../round22/engine";
import { Guard } from "../../round22/Guard";
import { Chat, Composer, Cursor, SimFrame, StatusLine, Titlebar, WINDOW, useSim, type SimProps } from "../../round22/parts";
import { useInView } from "../../round22/Shots";
import { useMedia } from "../../round22/site";
import { Block, Foot, StreamText, Ticker, TURN, WorkCard, nothing, stage, store, streamPlan, ticking, type Store } from "../../round22/turn";
import "../../round22/sim.css";
import { RECIPE } from "./recipe";
import tabA from "./recipe/tab-a.jpg";
import tabB from "./recipe/tab-b.jpg";

const PLAN = streamPlan(RECIPE.deltas);
const ANSWER = RECIPE.deltas.join("");
const QUESTIONS = [RECIPE.question];
const PICKED = [{ id: RECIPE.question.id, selected: [RECIPE.picked], text: "", other: "", skipped: false }];

// The rail. Each tab shows a small picture of its page: two invented recipe pages (recipe.ts), drawn once from the
// scene's own two photos and stored beside them.
type Site = keyof typeof RECIPE.tabs;
const FRAME: Record<Site, string> = { a: tabA.src, b: tabB.src };
type RailState = readonly TabRailTab[];
const tab = (site: Site, busy: boolean): TabRailTab => ({ id: site, title: RECIPE.tabs[site].title, shortTitle: RECIPE.tabs[site].site, frame: FRAME[site], state: busy ? "busy" : "idle", stateLabel: busy ? RECIPE.app.agentUsing : undefined, onOpen: nothing, onClose: nothing });
const RAIL = { none: [] as RailState, one: [tab("a", true)], two: [tab("b", true), tab("a", true)], idle: [tab("b", false), tab("a", false)] } as const;
const LABELS = { region: RECIPE.app.region, close: RECIPE.app.close, more: RECIPE.app.more };
function Rail({ rail, still }: { rail: Store<RailState>; still: boolean }) {
  const tabs = useSyncExternalStore(rail.subscribe, rail.get);
  return <TabRail labels={LABELS} max={4} mode="full" reducedMotion={still} tabs={tabs} view="carry" />;
}

const picked = (ctx: Ctx) => [...ctx.el("q").querySelectorAll<HTMLElement>("[data-question-option]")].find((node) => node.textContent?.includes(RECIPE.question.options[RECIPE.picked].label));
/** The picked option's place, in the window's own pixels (the card is the app's, so the option is found by its label). */
function option(ctx: Ctx) {
  const target = picked(ctx);
  if (!target) return { x: 0, y: 0 };
  const base = ctx.root.getBoundingClientRect(), box = target.getBoundingClientRect();
  const scale = base.width / ctx.root.offsetWidth || 1;
  return { x: (box.left - base.left) / scale + Math.min(120, (box.width / scale) * 0.3), y: (box.top - base.top) / scale + (box.height / scale) * 0.5 };
}
/** The pointer rests on the option: the card marks it (its own highlight, moved as the arrow key moves it). */
function mark(ctx: Ctx) {
  const target = picked(ctx);
  if (!target || target.dataset.highlighted === "true") return;
  ctx.el("q").querySelector('[data-slot="composer-question-panel"]')?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
}

/** The document row of the answer's list, in the window's own pixels. */
const row = (ctx: Ctx) => ctx.el("art").querySelector<HTMLElement>("button, [role='button'], a, li");
function rowPoint(ctx: Ctx) {
  const target = row(ctx);
  if (!target) return { x: 0, y: 0 };
  const base = ctx.root.getBoundingClientRect(), box = target.getBoundingClientRect();
  const scale = base.width / ctx.root.offsetWidth || 1;
  return { x: (box.left - base.left) / scale + Math.min(150, (box.width / scale) * 0.4), y: (box.top - base.top) / scale + (box.height / scale) * 0.55 };
}
function pressRow(ctx: Ctx) {
  if (ctx.instant) return;
  const target = row(ctx);
  if (target) ctx.anims.push(target.animate([{ transform: "scale(1)" }, { transform: "scale(0.985)", offset: 0.4 }, { transform: "scale(1)" }], { duration: 200, easing: "ease-out" }));
}
/** The document opens beside the conversation, as the app's file viewer does; its title-bar button shows it is open. */
const reading = (on: boolean): Step => (ctx) => {
  ctx.root.toggleAttribute("data-doc", on);
  ctx.root.querySelector('[data-pane="viewer"]')?.setAttribute("aria-pressed", String(on));
};

function recipeScript(rail: Store<RailState>, size: SimProps["size"]) {
  const set = (state: RailState): Step => call(() => rail.set(state));
  const railed = (on: boolean): Step => (ctx) => { ctx.root.toggleAttribute("data-rail", on); };
  const typing = [...RECIPE.ask].length * 45;
  const { width, height } = WINDOW[size];
  // The camera (owner 2026-12-06), on a stage only: the composer close up while the request is typed and sent, back
  // out, then the window's full width, following the newest message; the question card close up; the newest message
  // again until the answer is done; back out for the press on the document row; the document's full width to end on.
  const latest = (key: string, ms = 520): Step => cam(across(under(key, 26)), ms, CAM_FOLLOW);
  let play = script()
    .go(set(RAIL.none), railed(false), reading(false), anchor(false), scrollTop("u", 0, 14), glide("cursor", at(width * 0.8, height * 0.94), 0), cam(whole(), 0)).wait(700)
    .go(cam(close("composer", 0.6), 1100)).wait(1150)
    .go(show("ph"), show("send"), type("ask", 45)).wait(typing + 300)
    .go(press("sendbtn"), clear("ask"), hide("ph"), hide("send"), show("u")).wait(520)
    .go(cam(whole(), 1000)).wait(1050)
    // 버틀러 is answering: the status line under the request, as the app shows it.
    .go(show("g1", "g1.0"), cam(across(under("u", 26)), 1100)).wait(1300)
    // 버틀러 asks before it searches: the app's question card, in the transcript.
    .go(hide("g1", "g1.0"), show("q"), follow("q", 320, 14), cam(close("q", 0.66), 1000)).wait(1250)
    .go(show("cursor"), glide("cursor", option, 900)).wait(950)
    .go(call(mark)).wait(750)
    // One single-choice question: picking the option answers it. The card gives way to the answered record.
    .go(hide("q", "cursor"), show("qa"), scrollTop("u", 320, 14)).wait(350)
    .go(cam(across(under("qa", 60)), 1000)).wait(600)
    // The chat hands the site work over, and the work card appears.
    .go(show("g1", "g1.0"));
  play = ticking(play, "g1", 0, 1).wait(1300)
    .go(hide("g1", "g1.1"), show("c1"), follow("c1", 320, 14), latest("c1", 700)).wait(900)
    // The work session opens 버틀러's tabs beside the conversation; the card names what is being done now.
    .go(...stage(0, 1), railed(true), set(RAIL.one)).wait(1500)
    .go(set(RAIL.two)).wait(1900)
    .go(...stage(1, 2)).wait(1500)
    .go(set(RAIL.idle)).wait(800)
    .go(set(RAIL.none), railed(false), ...stage(2, 3)).wait(1000)
    // The result comes back to the chat as its answer.
    .go(show("c2", "g2", "g2.0"), follow("c2", 320, 14), latest("c2", 700));
  play = ticking(play, "g2", 0, 2).wait(500);
  PLAN.cues.forEach((keys) => { play = (keys.length ? play.go(show(...keys), follow(keys[keys.length - 1]!, 200, 40), latest(keys[keys.length - 1]!, 420)) : play).wait(100); });
  play = play.go(show("cards", "prep"), follow("c2", 420, 8), latest("c2")).wait(500);
  RECIPE.cards.items.forEach((_, index) => { play = play.go(show(`card${index}`), follow("c2", 380, 8), latest("c2")).wait(600); });
  return play
    .go(show("rcp"), follow("c2", 520, 8), latest("c2")).wait(1500)
    .go(hide("g2", "prep"), show("art", "foot2", "done"), follow("c2", 520, 8), latest("c2")).wait(1500)
    // The answer is done: back out to the whole window, and the document row is pressed.
    .go(cam(whole(), 1000)).wait(1100)
    .go(show("cursor"), glide("cursor", rowPoint, 900)).wait(1050)
    .go(call(pressRow)).wait(260)
    // The recipe opens as a document beside the conversation. The conversation narrows from its end (the pressed row
    // stays where it is; nothing scrolls; owner 2026-12-06).
    .go(hide("cursor"), anchor(true), reading(true)).wait(1000)
    // The document's full width from its top, read down to its end, then the whole window: the scene rests there.
    .go(cam(pane("doc"), 1200)).wait(1900)
    .go(cam(pane("doc", 1), 3400, "cubic-bezier(0.4, 0, 0.3, 1)")).wait(4100)
    .go(cam(whole(), 1200)).wait(1300).stillHere().wait(4200)
    .end();
}

export function RecipeSim(props: SimProps) {
  const root = useRef<HTMLDivElement | null>(null);
  const [rail] = useState(() => store<RailState>(RAIL.none));
  useSim(root, () => recipeScript(rail, props.size), props);
  const r = RECIPE.recipe;
  return (
    <SimFrame camera={props.camera} simRef={root} size={props.size}>
      <Titlebar titles={[{ text: RECIPE.title }]} trailing={<IconButton label={RECIPE.app.browser} pane="browser" tabIndex={-1}><Globe2 size="md" /></IconButton>} />
      <div className="n-carry" data-panels="">
        <Chat composer={<Composer bare lines={[{ k: "ask", text: RECIPE.ask }]} size={props.size} />} over={<div className="n-rail"><Rail rail={rail} still={props.still} /></div>}>
          <div className="n-msg n-rise" data-k="u" data-side="user">
            <MessageRow footer={<MessageFooter><Typo.Text as="time" numeric="tabular">{RECIPE.askTime}</Typo.Text><CopyButton copiedLabel={APP.copied} label={APP.copy} text={RECIPE.ask} /></MessageFooter>} role="user">{RECIPE.ask}</MessageRow>
          </div>
          <div className="n-stream" data-k="q" style={{ pointerEvents: "none" }}>
            <ComposerQuestionPanel labels={RECIPE.panelLabels} onCollapse={nothing} onSkip={nothing} onSubmit={nothing} placement="conversation" questions={QUESTIONS} />
          </div>
          <div className="n-stream" data-k="qa"><QuestionAnswerCard answers={PICKED} labels={RECIPE.answerLabels} questions={QUESTIONS} /></div>
          <div className="n-msg n-swap">
            <div className="n-fade n-status" data-k="g1"><Ticker k="g1" seconds={2} /></div>
            <div className="n-rise" data-k="c1">
              <MessageRow role="assistant">
                <Stack gap="md">
                  <span><Button iconEnd={<ChevronRight size="sm" />} tabIndex={-1} text={APP.activityDone} type="button" variant="inline" /></span>
                  <WorkCard stages={RECIPE.work.stages} title={RECIPE.work.title} />
                </Stack>
                <Foot text={RECIPE.work.title} time={RECIPE.first.time} worked={RECIPE.first.worked} />
              </MessageRow>
            </div>
          </div>
          <div className="n-msg n-rise" data-k="c2">
            <MessageRow role="assistant">
              <Stack gap="md">
                <StreamText plan={PLAN} />
                <div className="n-stream" data-k="cards">
                  <Block title={RECIPE.cards.title}>
                    <Stack gap="sm">
                      {RECIPE.cards.items.map((item, index) => (
                        <div className="n-stream" data-k={`card${index}`} key={item.title}>
                          <ItemCard media={<MediaFrame alt={item.title} aspect="1:1" fit="cover" placeholder src={item.photo} />} showLessLabel={TURN.showLess} showMoreLabel={TURN.showMore}
                            source={{ site: item.site, label: TURN.open(item.site), onOpen: nothing }} text={item.text} title={item.title}
                            actions={<><DoneIconButton announce={false} doneLabel={TURN.savedToLibrary} icon={<Library size="sm" />} label={TURN.saveToLibrary} onAction={nothing} /><CopyButton copiedLabel={TURN.copiedCard} label={TURN.copy} text={item.text} /></>} />
                        </div>
                      ))}
                    </Stack>
                  </Block>
                </div>
                <div className="n-stream" data-k="rcp">
                  <Block title={r.title}>
                    <MarkdownContent>
                      <p><strong>{r.meta}</strong></p>
                      <p><strong>{r.labels.ingredients}:</strong> {r.ingredients}</p>
                      <p><strong>{r.labels.sauce}:</strong> {r.sauce}</p>
                      <p><strong>{r.how}</strong></p>
                      <ol>{r.steps.map((step) => <li key={step}>{step}</li>)}</ol>
                    </MarkdownContent>
                  </Block>
                </div>
                <div className="n-stream" data-k="g2"><div className="n-status"><Ticker k="g2" seconds={3} /></div></div>
                <div className="n-stream" data-k="art">
                  <ArtifactList aria-label={TURN.artifacts} items={[
                    { id: "doc", title: RECIPE.document, icon: <FileText size="lg" />, onOpen: nothing },
                    { id: "work", title: RECIPE.work.title, description: TURN.viewWork, icon: <Eye size="lg" />, onOpen: nothing },
                  ]} />
                </div>
              </Stack>
              <div className="n-stream" data-k="foot2"><Foot text={ANSWER} time={RECIPE.answer.time} worked={RECIPE.answer.worked} /></div>
              <div className="n-stream" data-k="prep"><MessageStatusRow><StatusLine done label={TURN.preparing} /></MessageStatusRow></div>
              <div className="n-stream" data-k="done"><MessageStatusRow><StatusLine done label={APP.answerDone} /></MessageStatusRow></div>
            </MessageRow>
          </div>
        </Chat>
        <div className="n-doc" data-k="doc">
          <div className="n-doc-head">
            <DocumentEditorHeader
              actions={<Inline gap="xs" wrap={false}><IconButton label={RECIPE.doc.versions} tabIndex={-1}><History size="sm" /></IconButton><IconButton label={RECIPE.doc.originalChat} tabIndex={-1}><MessageSquare size="sm" /></IconButton><IconButton label={RECIPE.doc.export} tabIndex={-1}><Download size="sm" /></IconButton></Inline>}
              controls={<IconButton label={RECIPE.doc.close} tabIndex={-1}><X size="sm" /></IconButton>}
              note={RECIPE.doc.saved} title={<Typo.PanelTitle as="h2" truncate>{RECIPE.document}</Typo.PanelTitle>} />
          </div>
          <div className="n-doc-body">
            <DocumentEditor title={null}>
              <div className={documentEditorClasses.root}>
                <h1>{r.title}</h1>
                <p>{RECIPE.doc.intro}</p>
                <p><strong>{r.meta}</strong></p>
                <h2>{r.labels.ingredients}</h2>
                <ul><li><strong>{RECIPE.doc.main}:</strong> {r.ingredients}</li><li><strong>{r.labels.sauce}:</strong> {r.sauce}</li></ul>
                <h2>{r.how}</h2>
                <ol>{r.steps.map((step) => <li key={step}>{step}</li>)}</ol>
                <h2>{RECIPE.doc.sources}</h2>
                <div className="n-doc-cards">
                  {RECIPE.cards.items.map((item) => (
                    <ItemCard key={item.title} media={<MediaFrame alt={item.title} aspect="1:1" fit="cover" placeholder src={item.photo} />} showLessLabel={TURN.showLess} showMoreLabel={TURN.showMore}
                      source={{ site: item.site, label: TURN.open(item.site), onOpen: nothing }} text={item.text} title={item.title} />
                  ))}
                </div>
              </div>
            </DocumentEditor>
          </div>
        </div>
      </div>
      <Cursor />
    </SimFrame>
  );
}

/** The window on the page: played while it is on screen; `still` (and reduced motion) shows its end. */
export function RecipeShot({ still = false, at = 99000 }: { still?: boolean; /** With `still`: the moment to hold (the scene's end when left out). */ at?: number }) {
  const theme = useSiteTheme() ?? "light";
  const calm = useMedia("(prefers-reduced-motion: reduce)");
  const { ref, inView, near } = useInView<HTMLDivElement>();
  const [round, setRound] = useState(0);
  return (
    <div className={`theme-${theme} n-window s-window`} data-far={near ? undefined : ""} data-rest={inView ? undefined : ""} data-size="desktop" ref={ref}>
      <Guard>
        {calm || still ? <RecipeSim at={still ? at : 99000} bar={null} key="still" onEnded={nothing} playing={false} size="desktop" still />
          : <RecipeSim bar={null} key={round} onEnded={() => setRound((now) => now + 1)} playing={inView} size="desktop" still={false} />}
      </Guard>
    </div>
  );
}
