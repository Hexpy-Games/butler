// Round 35: 먼저 말 걸기, as the app shows it in 대화 (origin/main 82cd9a7f86:
// InitiatedPanels → OnceProposal / DecisionActions / SettledSuggestion). 버틀러's own message arrives with its two
// answers under it (conversation.initiated.noThanks "괜찮아요", soundsGood "좋아요"); after "좋아요" the answers give way
// to the app's settled line (onceAccepted: "할게요 · <일>"). The message text and the work's name are examples of what
// 버틀러 writes. In 대화 the answer is a bubble; the composer is left out (owner 2026-12-05). Plays once when it comes into view; under reduced motion it shows the proposal as it arrives.
import "@/butler-ds/tokens.css";
import { Button, ButtonContainer, MarkdownContent, MessageBubble, MessageRow, Stack, Typo } from "@/butler-ds";
import { useCallback, useEffect, useRef } from "react";
import { useSiteTheme } from "../../ds/web/hooks/useSiteTheme";
import { at, glide, hide, on, press, script, scrollTop, show, type Player } from "../round22/engine";
import { Guard } from "../round22/Guard";
import { Chat, Composer, Cursor, Msg, SimFrame, Titlebar, WINDOW, useSim } from "../round22/parts";
import "../round22/sim.css";
import { L } from "../lang";

const COPY = {
  title: L("대화", "Chat"),
  text: L("지난주에 받은 이사 견적서 세 건이 서랍에 그대로 있습니다. 금액과 포함 내역을 표로 비교해 둘까요?", "The three moving quotes you got last week are still in your library. Shall I compare the prices and what each includes in a table?"),
  no: L("괜찮아요", "No thanks"), yes: L("좋아요", "Sounds good"), done: L("할게요 · 이사 견적서 비교", "Will do · Compare moving quotes"),
};
const MARK = { asked: 0 };
const nothing = () => undefined;

function proactiveScript() {
  const { width, height } = WINDOW.note;
  const play = script()
    .go(scrollTop("a", 0, 14), glide("cursor", at(width * 0.7, height * 0.9), 0)).wait(700)
    .go(show("a")).wait(900)
    .go(show("acts")).wait(500);
  MARK.asked = play.now;
  return play.wait(1500)
    .go(show("cursor"), glide("cursor", on("yes"), 1000)).wait(1300)
    .go(press("yes")).wait(380)
    .go(hide("acts"), hide("cursor"), show("done")).wait(1400).end();
}

function Sim({ control }: { control: (player: Player | null) => void }) {
  const root = useRef<HTMLDivElement | null>(null);
  useSim(root, proactiveScript, { bar: null, control, onEnded: nothing, playing: false, size: "note", still: false });
  return (
    <SimFrame simRef={root} size="note">
      <Titlebar titles={[{ text: COPY.title }]} />
      <Chat composer={<Composer lines={[]} size="note" />}>
        <Msg k="a">
          <Stack gap="sm">
            <MessageRow bubble role="assistant"><MessageBubble><MarkdownContent><p>{COPY.text}</p></MarkdownContent></MessageBubble></MessageRow>
            <div style={{ display: "grid" }}>
              <div className="n-fade" data-k="acts" style={{ gridArea: "1 / 1" }}>
                <ButtonContainer justify="end" size="sm">
                  <Button size="sm" tabIndex={-1} type="button" variant="secondary">{COPY.no}</Button>
                  <span data-k="yes"><Button size="sm" tabIndex={-1} type="button">{COPY.yes}</Button></span>
                </ButtonContainer>
              </div>
              <div className="n-fade" data-k="done" style={{ gridArea: "1 / 1", alignSelf: "center" }}><Typo.Caption as="span" tone="secondary">{COPY.done}</Typo.Caption></div>
            </div>
          </Stack>
        </Msg>
        <Cursor />
      </Chat>
    </SimFrame>
  );
}

export function ProactiveScreen() {
  const theme = useSiteTheme() ?? "light";
  const frame = useRef<HTMLDivElement | null>(null);
  const player = useRef<Player | null>(null);
  const seen = useRef(false);
  const start = useCallback(() => {
    const made = player.current;
    if (!made || !seen.current) return;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) made.seek(MARK.asked); else made.play();
  }, []);
  const control = useCallback((made: Player | null) => { player.current = made; start(); }, [start]);
  useEffect(() => {
    const element = frame.current;
    if (!element) return undefined;
    const observer = new IntersectionObserver((entries) => { if (entries.some((entry) => entry.isIntersecting)) { seen.current = true; observer.disconnect(); start(); } }, { threshold: 0.6 });
    observer.observe(element);
    return () => observer.disconnect();
  }, [start]);
  return (
    <div className={`theme-${theme} n-window s-window`} data-size="note" ref={frame}>
      <Guard><Sim control={control} /></Guard>
    </div>
  );
}
