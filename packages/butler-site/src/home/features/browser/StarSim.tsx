// Round 45 (owner 2026-12-06: built anew on the app's own layout, with the camera). The
// main page's browser scene. The visitor is reading a feed in 버틀러's browser, turns on 요소 선택, picks a photo of the
// night sky, drags it into the conversation and asks which constellation it is; 버틀러 answers in the conversation.
//
// The window is the app's with the browser open (AdaptiveShell frame="cards"): the conversation card and the browser
// sheet are two cards on the shell, 8px apart; the sheet is the app's BrowserPane in its card mode (tab row, toolbar,
// page card), composed as the app composes it (components/browser/AddressRow, BrowserArea, BrowserPointerOverlay) and
// checked against the owner's screenshot of the app (2026-12-06): the tab row's 내 탭 가져오기, the address field's
// bookmark star, the toolbar's 요소 선택 · 북마크 · 다운로드 · 더 보기, the pick band, the selection bar over the page, and the
// picked element as a chip under the composer's text, the composer's permission control as an icon (the card is narrow).
// Left out: the sidebar (closed), the composer's context ring and model name (owner, round 36).
//
// What is invented: the feed site (an example host, no real service's name or look), its accounts and posts, and the
// picture itself, which is drawn (scratch script; no downloaded material). The picture is Orion with its stars at
// their catalogue places, so the answer is true of it: the belt's three stars in a row, Betelgeuse (red, upper left),
// Rigel (blue-white, lower right) and the Orion Nebula under the belt.
import "@/butler-ds/tokens.css";
import { ShellFrameContext } from "@/butler-ds/blocks/AdaptiveShell/shellFrame";
import {
  AddressField, ArrowLeft, ArrowRight, AttachmentList, Bookmark, BrowserPane, BrowserToolbar, Button, ButtonContainer, Copy, Download, DragPreview, Globe2, IconButton, ImageIcon, MarkdownContent, MessageRow,
  MessageSquarePlus, MoreHorizontal, PageBand, PageCard, Pick, PickOutline, RefreshCcw, Scrap, SelectionBar, TabIn, TabStrip,
} from "@/butler-ds";
import { memo, useLayoutEffect, useRef, useState } from "react";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { APP, BROWSER, TAB_LABELS } from "../../round22/copy";
import { cam, clear, close, fit, flag, follow, glide, hide, on, pane, press, script, scrollTop, show, type, whole, type Framing, type Step } from "../../round22/engine";
import { Guard } from "../../round22/Guard";
import { favicon } from "../../round22/pages";
import { AnswerFoot, Chat, Composer, Cursor, Flow, Msg, SimFrame, StatusLine, Titlebar, useSim, type SimProps } from "../../round22/parts";
import { useInView } from "../../round22/Shots";
import { useMedia } from "../../round22/site";
import "../../round22/sim.css";
import feedKo from "./star/feed.jpg";
import feedEn from "./star/feed-en.jpg";
import orion from "./star/orion.jpg";
import { L } from "../../lang";

const feed = L(feedKo, feedEn);

const nothing = () => undefined;
export const STAR = {
  title: L("별자리 사진", "Constellation photo"),
  tab: L("홈 : 별밤", "Home : Starry Night"), host: "byeolbam.example", path: "/home",
  picked: L("밤하늘 기록의 사진", "A photo by Night Sky Log"),
  hoverTag: "img · 340 × 340",
  ask: L("이 사진에 찍힌 별자리가 뭐야?", "Which constellation is in this photo?"),
  answer: L("오리온자리입니다. 가운데에 나란히 놓인 별 세 개가 오리온의 허리띠이고, 왼쪽 위의 붉은 별이 베텔게우스, 오른쪽 아래의 푸른 별이 리겔입니다. 허리띠 아래 붉게 번진 곳은 오리온 대성운입니다.", "That's Orion. The three stars in a row in the middle are Orion's Belt, the red star at the upper left is Betelgeuse, and the blue star at the lower right is Rigel. The red glow below the belt is the Orion Nebula."),
  worked: L("4초", "4s"), time: L("오후 10:32", "10:32 PM"),
} as const;
/** The feed page is one picture on a 774 x 660 sheet that fills the page area from its top left; the photo's place on it. */
const SHEET = { width: 774, height: 660 }, PHOTO = { x: 138, y: 110, width: 340, height: 340 };
/** The app's own strings (butler-i18n ko: browser.*). */
const UI = { bringTab: L("내 탭 가져오기", "Bring in a tab"), downloads: L("다운로드", "Downloads"), pickHint: L("페이지 요소 선택", "Pick page elements"), pickFirst: L("먼저 요소를 선택하세요", "Pick an element first"), picked: L("1개 선택됨", "1 selected"), attach: L("대화에 첨부", "Add to chat"), saveImage: L("이미지 저장", "Save image"), copyText: L("텍스트 복사", "Copy text"), scrap: L("스크랩", "Scrap"), clear: L("선택 해제", "Clear"),
  address: { field: L("주소", "Address"), placeholder: L("검색 또는 URL 입력", "Search or enter URL"), secure: L("안전한 연결", "Secure connection"), insecure: L("주의 요함", "Not secure"), bookmarkAdd: L("북마크 추가", "Add bookmark"), bookmarked: L("북마크됨", "Bookmarked") } } as const;
const ACTIONS = [
  { id: "attach", label: UI.attach, icon: <MessageSquarePlus size="sm" />, onSelect: nothing },
  { id: "save-image", label: UI.saveImage, icon: <ImageIcon size="sm" />, onSelect: nothing },
  { id: "copy-text", label: UI.copyText, icon: <Copy size="sm" />, onSelect: nothing },
  { id: "scrap", label: UI.scrap, icon: <Scrap size="sm" />, onSelect: nothing },
];
const ICON = favicon("#1c2a4a", "별");
const chip = [{ id: "pick", name: STAR.picked, meta: STAR.host, element: { site: STAR.host }, thumbnail: { src: orion.src, fit: "contain" as const } }];
const TABS = [{ id: "c", kind: "conversation" as const, label: STAR.title, tabs: [{ id: "t", title: STAR.tab, faviconSrc: ICON }] }];

const Pane = memo(function Pane({ still }: { still: boolean }) {
  const [content, setContent] = useState<HTMLDivElement | null>(null);
  const [box, setBox] = useState<{ width: number; height: number } | null>(null);
  useLayoutEffect(() => { if (content) setBox({ width: content.clientWidth, height: content.clientHeight }); }, [content]);
  const scale = box ? Math.max(box.width / SHEET.width, box.height / SHEET.height) : 1;
  const photo = { x: PHOTO.x * scale, y: PHOTO.y * scale, width: PHOTO.width * scale, height: PHOTO.height * scale };
  return (
    <BrowserPane label={BROWSER.browser} placement="conversation"
      tabs={<TabStrip activeTabId="t" groups={TABS} hideChip labels={TAB_LABELS} onActivate={nothing} onClose={nothing} onNewTab={nothing} onNewTabInGroup={nothing}
        trailing={<Button iconStart={<TabIn size="sm" />} size="xs" tabIndex={-1} variant="ghost">{UI.bringTab}</Button>} />}
      toolbar={(
        <BrowserToolbar
          actions={<ButtonContainer size="icon-sm">
            <span className="n-stack" data-k="pickbtn"><IconButton label={BROWSER.labels.pick} tabIndex={-1}><Pick size="md" /></IconButton><span className="n-fade" data-k="btn-pick"><IconButton label={BROWSER.labels.pick} pressed tabIndex={-1}><Pick size="md" /></IconButton></span><span className="n-fade" data-k="btn-picked"><IconButton badge={1} label={BROWSER.labels.pick} pressed tabIndex={-1}><Pick size="md" /></IconButton></span></span>
            <IconButton label={BROWSER.labels.bookmarks} tabIndex={-1}><Bookmark size="md" /></IconButton><IconButton label={UI.downloads} tabIndex={-1}><Download size="md" /></IconButton>
            <IconButton label={BROWSER.labels.more} tabIndex={-1}><MoreHorizontal size="sm" /></IconButton></ButtonContainer>}
          address={<AddressField labels={UI.address} onSubmit={nothing} onToggleBookmark={nothing} url={`https://${STAR.host}${STAR.path}`} />}
          navigation={<ButtonContainer size="icon-sm"><IconButton label={BROWSER.labels.back} tabIndex={-1}><ArrowLeft size="md" /></IconButton><IconButton disabled label={BROWSER.labels.forward} tabIndex={-1}><ArrowRight size="md" /></IconButton>
            <IconButton label={BROWSER.labels.reload} tabIndex={-1}><RefreshCcw size="md" /></IconButton></ButtonContainer>} />
      )}>
      <PageCard contentRef={setContent} data-k="card" holder="none" onBoundsChange={nothing} reserveBand
        band={(
          <div className="n-fade" data-k="band-pick">
            <PageBand actions={<ButtonContainer size="xs"><Button size="xs" text={BROWSER.finish} variant="outline" /></ButtonContainer>} detail={BROWSER.pickHint} hint={BROWSER.pickKeys} icon={<Pick size="md" />} label={BROWSER.pickMode} tone="pick" />
          </div>
        )}
        overlay={box ? (
          <>
            <div className="n-spot" data-k="photo" style={{ left: photo.x, top: photo.y, width: photo.width, height: photo.height }} />
            <div className="n-spot" data-k="focus" style={{ left: photo.x - 60, top: photo.y - 44, width: photo.width + 120, height: box.height - photo.y + 44 }} />
            <div className="n-layer n-fade" data-k="pick-hover"><PickOutline height={box.height} hover={photo} hoverLabel={STAR.hoverTag} reducedMotion={still} width={box.width} /></div>
            <div className="n-layer n-fade" data-k="bar0"><SelectionBar actions={ACTIONS} clearLabel={UI.clear} count={0} emptyReason={UI.pickFirst} hint={UI.pickHint} label={UI.pickHint} onClear={nothing} /></div>
            <div className="n-layer n-fade" data-k="bar1"><SelectionBar actions={ACTIONS} clearLabel={UI.clear} count={1} label={UI.picked} onClear={nothing} /></div>
            <div className="n-layer n-fade" data-k="pick-on"><PickOutline height={box.height} picks={[{ id: "photo", rect: photo }]} reducedMotion={still} width={box.width} /></div>
          </>
        ) : undefined}>
        <div className="n-pages"><img alt="" className="n-page" decoding="sync" draggable={false} src={feed.src} /></div>
      </PageCard>
    </BrowserPane>
  );
});

/** With no band the app starts the page card under the (empty) band row. Paint only (as in round22/BrowserSim). */
const bandRow = (empty: boolean): Step => (ctx) => { const card = ctx.el("card"); card.toggleAttribute("data-noband", empty); card.style.setProperty("--page-card-top", empty ? "var(--browser-band-height)" : "0px"); };
/** A shot for a wide stage and another for a narrow one (a phone's, where the whole window would be too small to read). */
const either = (wide: Framing, narrow: Framing): Framing => (ctx, lens) => (lens.aspect < 1.25 ? narrow : wide)(ctx, lens);

function starScript() {
  const typing = [...STAR.ask].length * 70;
  // The camera: the whole window; the browser's top while 요소 선택 is turned on; close on the photo for the pick;
  // back out for the drag across to the conversation; close on the composer for the question; the conversation while
  // 버틀러 answers; the whole window to end on.
  const all = either(whole(), pane("pane"));
  const talk = either(close(["u", "c"], 0.46), close(["u", "c"], 0.36));
  return script()
    .go(bandRow(true), scrollTop("u", 0, 14), glide("cursor", on("photo", 1.2, 0.3), 0), cam(all, 0)).wait(1000)
    // The visitor is reading the feed. 요소 선택 is turned on: the band says what to do.
    .go(cam(pane("pane"), 1100), show("cursor"), glide("cursor", on("pickbtn"), 1000)).wait(1250)
    .go(press("pickbtn"), bandRow(false), show("btn-pick", "band-pick", "bar0")).wait(900)
    // The photo is pointed at and picked.
    .go(cam(fit("focus", 8), 1100), glide("cursor", on("photo", 0.56, 0.52), 1000)).after(800, show("pick-hover")).wait(1700)
    .go(hide("pick-hover", "bar0"), show("pick-on", "btn-picked", "bar1")).wait(1000)
    // It is dragged across into the conversation.
    .go(show("drag"), cam(all, 1200), glide("cursor", on("composer", 0.4, 0.4), 1300)).wait(1450)
    .go(hide("drag"), flag("chips", "on"), show("chip")).wait(350)
    // The question.
    .go(cam(close("composer", 0.56), 1000)).wait(1050)
    .go(hide("cursor"), show("ph"), show("send"), type("ask", 70)).wait(typing + 350)
    .go(press("sendbtn"), clear("ask"), hide("ph"), hide("send"), flag("chips", "on", false), hide("chip"), show("u"), hide("pick-on", "btn-pick", "btn-picked", "band-pick", "bar1"), bandRow(true)).wait(450)
    .go(cam(talk, 1000), show("g")).wait(1900)
    // 버틀러 answers from the picture it was handed.
    .go(hide("g"), show("c"))
    .flow("ans", STAR.answer, [follow("c", 0, 10)])
    .go(show("foot"), follow("c", 300, 6)).wait(1800)
    .go(cam(all, 1200)).wait(1300).stillHere().wait(4600)
    .end();
}

export function StarSim(props: SimProps) {
  const root = useRef<HTMLDivElement | null>(null);
  useSim(root, starScript, props);
  return (
    <SimFrame camera={props.camera} simRef={root} size={props.size}>
      <Titlebar titles={[{ text: STAR.title }]} trailing={<IconButton label={BROWSER.hidePane} pane="browser" pressed tabIndex={-1}><Globe2 size="md" /></IconButton>} />
      <div className="n-duo" data-panel-layout="docked">
        <Chat composer={<Composer below={<div className="n-chips" data-k="chips"><div className="n-pop" data-k="chip"><AttachmentList items={chip} onRemove={nothing} removeLabel={BROWSER.labels.remove} variant="chips" /></div></div>}
          lines={[{ k: "ask", text: STAR.ask }]} size={props.size} />}>
          <Msg k="u" side="user">
            <div className="n-sent"><AttachmentList items={chip} variant="chips" /></div>
            <MessageRow role="user">{STAR.ask}</MessageRow>
          </Msg>
          <div className="n-msg n-swap">
            <div className="n-fade n-status" data-k="g"><StatusLine label={APP.thinking} /></div>
            <div className="n-rise" data-k="c">
              <MessageRow role="assistant">
                <MarkdownContent><p><Flow k="ans" text={STAR.answer} /></p></MarkdownContent>
                <div className="n-fade" data-k="foot"><AnswerFoot text={STAR.answer} time={STAR.time} worked={STAR.worked} /></div>
              </MessageRow>
            </div>
          </div>
        </Chat>
        <ShellFrameContext.Provider value="cards"><div className="n-duo-pane" data-k="pane"><Pane still={props.still} /></div></ShellFrameContext.Provider>
      </div>
      <Cursor><div className="n-drag n-pop" data-k="drag"><DragPreview images={[{ src: orion.src }]} kind="elements" /></div></Cursor>
    </SimFrame>
  );
}

/** The scene on the page, on a stage of its own: played while it is on screen; reduced motion shows its end. */
export function StarShot() {
  const theme = useSiteTheme() ?? "light";
  const calm = useMedia("(prefers-reduced-motion: reduce)");
  const { ref, inView } = useInView<HTMLDivElement>();
  const [round, setRound] = useState(0);
  return (
    <div className={`theme-${theme} r-camstage`} data-rest={inView ? undefined : ""} ref={ref}>
      <Guard>
        {calm ? <StarSim at={99000} bar={null} camera key="still" onEnded={nothing} playing={false} size="duo" still />
          : <StarSim bar={null} camera key={round} onEnded={() => setRound((now) => now + 1)} playing={inView} size="duo" still={false} />}
      </Guard>
    </div>
  );
}

/** One moment of the scene held on its stage (the camera's shot at that time), for /features/browser/. */
export function StarStill({ at }: { at: number }) {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} r-camstage`} data-rest="">
      <Guard><StarSim at={at} bar={null} camera key={at} onEnded={nothing} playing={false} size="duo" still /></Guard>
    </div>
  );
}
