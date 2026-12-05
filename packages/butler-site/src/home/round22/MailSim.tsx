// Round 17. 일상 업무: one mail, one full cycle, and no decision taken for the user.
// 버틀러 speaks first, once: its report, the mail and the draft stream in as an answer does in the app (bursts of a
// few tokens, the bubble growing with them, the view pinned to it), and the visitor answers at once: "send it as it is", allows
// the send, and 버틀러 confirms. This is the app's general 대화, where every 버틀러 message is a bubble.
import { Button, ButtonContainer, ComposerDecisionPanel, CopyButton, FolderPlus, IconButton, MarkdownContent, McpServer, MessageBubble, MessageFooter, MessageRow, MessageSquarePlus, SplitButton, Tag, Typo } from "@/butler-ds";
import { useRef } from "react";
import { APP, MAIL } from "./copy";
import { CAM_FOLLOW, across, at, cam, clear, close, follow, glide, hide, on, press, script, scroll, scrollTop, show, type, under, whole } from "./engine";
import { Chat, Composer, Cursor, Flow, Msg, SimFrame, StatusLine, Titlebar, WINDOW, useSim, type SimProps } from "./parts";

const nothing = () => undefined;
/** After the last line has landed: the visitor answers like someone at the keyboard. */
export const ANSWER_AFTER = 700;

function mailScript(size: SimProps["size"]) {
  const typing = [...MAIL.ask].length * 92;
  const { width, height } = WINDOW[size];
  // The camera (round 44), on a stage only: the window's width following what is being written, the composer close up
  // for the reply, the approval card close up, then the newest message again.
  const latest = (key: string, ms = 420) => cam(across(under(key, 30)), ms, CAM_FOLLOW);
  // The view stays pinned to the bottom of the message while it is written: instant jumps, as in the app.
  const pin = [follow("a", 0, 22), latest("a")];
  let play = script()
    // A new conversation fills from the top, as in the app.
    .go(scrollTop("a", 0, 10), glide("cursor", at(width * 0.82, height * 0.92), 0), cam(whole(), 0)).wait(600)
    .go(cam(across(() => 0), 1100)).wait(700)
    // 1. The live row first (버틀러's mark and its label); the bubble exists only once there is text.
    .go(show("pre")).wait(900)
    .go(hide("pre"), show("a"))
    // One message, streaming in as answers do: the report, then the mail, then the draft.
    .flow("lead", MAIL.lead, pin, [show("lead")]);
  [MAIL.from, ...MAIL.mail].forEach((text, index) => { play = play.flow(`m${index}`, text, pin, [...(index === 0 ? [show("m")] : []), show(`m${index}`)]); });
  [MAIL.draft, ...MAIL.reply, MAIL.sign].forEach((text, index) => { play = play.flow(`d${index}`, text, pin, [...(index === 0 ? [show("d")] : []), show(`d${index}`)]); });
  return play
    // The message is complete: its foot (actions, time) arrives once it has settled.
    .go(show("foot"), follow("a", 0), latest("a")).wait(ANSWER_AFTER)
    .go(cam(close("composer", 0.6), 1000)).wait(1050)
    // 2. "Send it as it is." Typed at once, sent at once.
    .go(show("ph"), show("send"), type("ask", 92)).wait(typing + 240)
    .go(press("sendbtn"), clear("ask"), hide("ph"), hide("send"), show("u"), scroll("u", 0)).wait(400)
    .go(cam(across(under("u", 40)), 1000)).wait(900)
    .go(show("think"), scroll("u", 0, 30)).wait(1000)
    // Sending goes outside, so the app asks once; the visitor allows it without lingering.
    .go(hide("think"), show("c"), scroll("c", 0), cam(close("c", 0.66), 1000), show("cursor"), glide("cursor", on("allow", 0.4, 0.5), 900)).wait(1700)
    .go(press("allow")).wait(300)
    // The tool runs: 대화 names it on the status line for as long as it takes, and keeps no record of it.
    .go(show("consent"), show("tool"), hide("cursor"), cam(across(under("c", 30)), 1000)).wait(1250)
    // 3. Sent, and what happens next: the answer streams in, then its foot; held to be read.
    .go(hide("tool"))
    .flow("sent", MAIL.sent, [scroll("sent", 0, 10)], [show("sent")])
    .go(show("sentfoot"), scroll("sent", 0, 10)).wait(1500)
    // Everything is done: back out to the whole window (owner 2026-12-06).
    .go(cam(whole(), 1200)).wait(1300).stillHere().wait(4200)
    .end();
}

const actions = (text: string, time: string) => (
  <MessageFooter>
    <CopyButton copiedLabel={APP.copied} label={APP.copy} text={text} />
    <IconButton label={APP.branchChat} tabIndex={-1}><MessageSquarePlus size="sm" /></IconButton>
    <IconButton label={APP.branchProject} tabIndex={-1}><FolderPlus size="sm" /></IconButton>
    <Typo.Text as="time" numeric="tabular">{time}</Typo.Text>
  </MessageFooter>
);

export function MailSim(props: SimProps) {
  const root = useRef<HTMLDivElement | null>(null);
  useSim(root, () => mailScript(props.size), props);
  return (
    <SimFrame camera={props.camera} simRef={root} size={props.size}>
      <Titlebar titles={[{ text: MAIL.title }]} />
      <Chat composer={<Composer lines={[{ k: "ask", text: MAIL.ask }]} size={props.size} />}>
        <div className="n-swap">
          <div className="n-fade n-status" data-k="pre"><StatusLine label={APP.thinking} /></div>
          <Msg k="a">
            <MessageRow bubble role="assistant">
              <MessageBubble>
                <MarkdownContent>
                  <p className="n-stream" data-k="lead"><Flow k="lead" text={MAIL.lead} /></p>
                  <blockquote className="n-stream" data-k="m">
                    <p className="n-from n-stream" data-k="m0"><Flow k="m0" text={MAIL.from} /></p>
                    {MAIL.mail.map((text, index) => <p className="n-stream" data-k={`m${index + 1}`} key={text}><Flow k={`m${index + 1}`} text={text} /></p>)}
                  </blockquote>
                  <blockquote className="n-stream" data-k="d">
                    <p className="n-from n-stream" data-k="d0"><Flow k="d0" text={MAIL.draft} /></p>
                    {MAIL.reply.map((text, index) => <p className="n-stream" data-k={`d${index + 1}`} key={text}><Flow k={`d${index + 1}`} text={text} /></p>)}
                    <p className="n-sign n-stream" data-k="d3"><Flow k="d3" text={MAIL.sign} /></p>
                  </blockquote>
                </MarkdownContent>
              </MessageBubble>
              <div className="n-fade" data-k="foot">{actions(MAIL.lead, MAIL.time)}</div>
            </MessageRow>
          </Msg>
        </div>
        <Msg k="u" side="user">
          <MessageRow footer={<MessageFooter><Typo.Text as="time" numeric="tabular">{MAIL.askTime}</Typo.Text><CopyButton copiedLabel={APP.copied} label={APP.copy} text={MAIL.ask} /></MessageFooter>} role="user">{MAIL.ask}</MessageRow>
        </Msg>
        <Msg k="c">
          <div className="n-swap">
            <div className="n-out" data-k="consent">
              <div className="n-status"><StatusLine label={APP.approvalWaiting} /></div>
              <ComposerDecisionPanel
                actions={(
                  <ButtonContainer justify="end" size="sm">
                    <Button size="sm" tabIndex={-1} type="button" variant="secondary">{MAIL.consent.deny}</Button>
                    <span data-k="allow"><SplitButton items={[{ key: "conversation", label: MAIL.consent.inChat, onSelect: nothing }]} menuLabel={MAIL.consent.scope} menuSide="top" onClick={nothing} size="sm" text={MAIL.consent.allow} /></span>
                  </ButtonContainer>
                )}
                aside={<Tag tone="warning">{MAIL.consent.risk}</Tag>} eyebrow={MAIL.consent.eyebrow} icon={<McpServer aria-hidden="true" size="lg" />} literal onOpen={nothing} placement="conversation" title={MAIL.consent.title} />
            </div>
            <div className="n-fade n-status" data-k="tool"><StatusLine label={MAIL.toolRunning} /></div>
            <div className="n-fade" data-k="sent">
              <MessageRow bubble role="assistant">
                <MessageBubble><MarkdownContent><p><Flow k="sent" text={MAIL.sent} /></p></MarkdownContent></MessageBubble>
                <div className="n-fade" data-k="sentfoot">{actions(MAIL.sent, MAIL.sentTime)}</div>
              </MessageRow>
            </div>
          </div>
        </Msg>
      </Chat>
      <Cursor />
    </SimFrame>
  );
}
