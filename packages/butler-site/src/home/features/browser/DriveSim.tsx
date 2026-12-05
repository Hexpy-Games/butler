// /features/browser/ "제어권은 언제나 나에게" (owner 2026-12-06: the lamp scenes are replaced
// by the current ones). One held moment of the 갈비찜 case: 버틀러 holds the tab of the invented recipe page, the tab's
// band says so ('버틀러가 조작 중', '직접 조작', '작업 중지': the app's AgentControl), and 버틀러's pointer shows where it is
// looking (AgentPointer). The window is the app's with the browser open, composed as in StarSim.tsx; the stage frames
// the browser card. The page is a drawn picture of the invented site (scratch script page.py, from the scene's photo).
import "@/butler-ds/tokens.css";
import { ShellFrameContext } from "@/butler-ds/blocks/AdaptiveShell/shellFrame";
import {
  AddressField, AgentPointer, ArrowLeft, ArrowRight, Bookmark, BrowserPane, BrowserToolbar, Button, ButtonContainer, ButlerThinkingMark, ChevronRight, CopyButton, Download, Globe2, IconButton, MessageFooter, MessageRow,
  MoreHorizontal, PageBand, PageCard, Pick, RefreshCcw, Square, Stack, TabIn, TabStrip, Typo,
} from "@/butler-ds";
import { useLayoutEffect, useRef, useState } from "react";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { APP, BROWSER, TAB_LABELS } from "../../round22/copy";
import { cam, pane, script } from "../../round22/engine";
import { Guard } from "../../round22/Guard";
import { favicon } from "../../round22/pages";
import { Chat, Composer, SimFrame, Titlebar, useSim, type SimProps } from "../../round22/parts";
import { WorkCard, nothing } from "../../round22/turn";
import "../../round22/sim.css";
import { RECIPE } from "./recipe";
import pageKo from "./recipe/page-b.jpg";
import pageEn from "./recipe/page-b-en.jpg";
import { L } from "../../lang";

const page = L(pageKo, pageEn);

/** The page is one picture on a 774 x 660 sheet; the paragraph 버틀러 is reading, on that sheet. */
const SHEET = { width: 774, height: 660 }, BUTTON = { x: 40, y: 178, width: 300, height: 76 };
const UI = { bringTab: L("내 탭 가져오기", "Bring in a tab"), downloads: L("다운로드", "Downloads"), address: { field: L("주소", "Address"), placeholder: L("검색 또는 URL 입력", "Search or enter URL"), secure: L("안전한 연결", "Secure connection"), insecure: L("주의 요함", "Not secure"), bookmarkAdd: L("북마크 추가", "Add bookmark"), bookmarked: L("북마크됨", "Bookmarked") } } as const;
const SITE = RECIPE.tabs.b;
const TABS = [{ id: "c", kind: "conversation" as const, label: RECIPE.title, state: "working" as const, tabs: [{ id: "t", title: SITE.title, faviconSrc: favicon("#c9652f", L("주", "W")), state: "working" as const }] }];

function Pane({ still }: { still: boolean }) {
  const [content, setContent] = useState<HTMLDivElement | null>(null);
  const [box, setBox] = useState<{ width: number; height: number } | null>(null);
  useLayoutEffect(() => { if (content) setBox({ width: content.clientWidth, height: content.clientHeight }); }, [content]);
  const scale = box ? Math.max(box.width / SHEET.width, box.height / SHEET.height) : 1;
  const target = { x: BUTTON.x * scale, y: BUTTON.y * scale, width: BUTTON.width * scale, height: BUTTON.height * scale };
  return (
    <BrowserPane label={BROWSER.browser} placement="conversation"
      tabs={<TabStrip activeTabId="t" groups={TABS} hideChip labels={TAB_LABELS} onActivate={nothing} onClose={nothing} onNewTab={nothing} onNewTabInGroup={nothing}
        trailing={<Button iconStart={<TabIn size="sm" />} size="xs" tabIndex={-1} variant="ghost">{UI.bringTab}</Button>} />}
      toolbar={(
        <BrowserToolbar
          actions={<ButtonContainer size="icon-sm"><IconButton label={BROWSER.labels.pick} tabIndex={-1}><Pick size="md" /></IconButton><IconButton label={BROWSER.labels.bookmarks} tabIndex={-1}><Bookmark size="md" /></IconButton>
            <IconButton label={UI.downloads} tabIndex={-1}><Download size="md" /></IconButton><IconButton label={BROWSER.labels.more} tabIndex={-1}><MoreHorizontal size="sm" /></IconButton></ButtonContainer>}
          address={<AddressField labels={UI.address} onSubmit={nothing} onToggleBookmark={nothing} url={`https://${SITE.site}/galbijjim`} />}
          navigation={<ButtonContainer size="icon-sm"><IconButton label={BROWSER.labels.back} tabIndex={-1}><ArrowLeft size="md" /></IconButton><IconButton disabled label={BROWSER.labels.forward} tabIndex={-1}><ArrowRight size="md" /></IconButton>
            <IconButton label={BROWSER.labels.reload} tabIndex={-1}><RefreshCcw size="md" /></IconButton></ButtonContainer>} />
      )}>
      <PageCard contentRef={setContent} holder="butler" onBoundsChange={nothing} reserveBand
        band={<PageBand actions={<ButtonContainer size="xs"><Button size="xs" text={BROWSER.takeOver} variant="default" /><Button iconStart={<Square size="sm" />} size="xs" text={BROWSER.stop} variant="outline" /></ButtonContainer>}
          icon={<ButlerThinkingMark size="sm" state={still ? "idle" : "working"} />} label={BROWSER.agent} tone="agent" />}
        overlay={box ? <AgentPointer at={{ x: target.x + target.width * 0.62, y: target.y + target.height * 0.6 }} height={box.height} labels={{ butler: BROWSER.butler, looking: BROWSER.looking }} mode="observe" reducedMotion target={target} width={box.width} /> : undefined}>
        <div className="n-pages"><img alt="" className="n-page" decoding="sync" draggable={false} src={page.src} /></div>
      </PageCard>
    </BrowserPane>
  );
}

function DriveSim(props: SimProps) {
  const root = useRef<HTMLDivElement | null>(null);
  useSim(root, () => script().go(cam(pane("pane"), 0)).wait(200).stillHere().wait(1000).end(), props);
  return (
    <SimFrame camera={props.camera} simRef={root} size={props.size}>
      <Titlebar titles={[{ text: RECIPE.title }]} trailing={<IconButton label={BROWSER.hidePane} pane="browser" pressed tabIndex={-1}><Globe2 size="md" /></IconButton>} />
      <div className="n-duo" data-panel-layout="docked">
        <Chat composer={<Composer lines={[]} size={props.size} />}>
          <div className="n-msg" data-side="user">
            <MessageRow footer={<MessageFooter><Typo.Text as="time" numeric="tabular">{RECIPE.askTime}</Typo.Text><CopyButton copiedLabel={APP.copied} label={APP.copy} text={RECIPE.ask} /></MessageFooter>} role="user">{RECIPE.ask}</MessageRow>
          </div>
          <div className="n-msg">
            <MessageRow role="assistant">
              <Stack gap="md">
                <span><Button iconEnd={<ChevronRight size="sm" />} tabIndex={-1} text={APP.activityDone} type="button" variant="inline" /></span>
                <WorkCard stages={[RECIPE.work.stages[1]]} title={RECIPE.work.title} />
              </Stack>
            </MessageRow>
          </div>
        </Chat>
        <ShellFrameContext.Provider value="cards"><div className="n-duo-pane" data-k="pane"><Pane still={props.still} /></div></ShellFrameContext.Provider>
      </div>
    </SimFrame>
  );
}

/** The held moment on a stage of its own, framed on the browser card. */
export function DriveStill() {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} r-camstage`} data-rest="">
      <Guard><DriveSim at={99000} bar={null} camera onEnded={nothing} playing={false} size="duo" still /></Guard>
    </div>
  );
}
