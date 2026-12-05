// The answer-block scene of /features/tasks/ (owner 2026-12-06: "현 계절의 별자리 정보를
// 카드로 만들어서 답변하는 상황 … [차트](줄바꿈)[카드4개]"). One finished turn in the desktop window, taller than the
// other scenes: the request, the answer's text, a chart block (서울의 일몰) and a cards block (겨울 별자리 넷).
// The blocks are the app's own, composed as the app composes them: the chart as AnswerChart does (ChartLegend,
// ChartContainer size="panel", recharts LineChart with the same axes and grid), the cards as AnswerCards does (Grid of
// ItemCard with a 1:1 MediaFrame and the save and copy buttons; columns by the app's rule, useAnswerCardGrid).
// Demo content: the sunset minutes are approximate values for Seoul; the four pictures are drawn from the stars' real
// positions (scratch script sky.py), not photographs. No source line: the answer cites no page.
import "@/butler-ds/tokens.css";
import { CHART_COLORS, ChartContainer, ChartLegend, CopyButton, DoneIconButton, Grid, ItemCard, Library, MediaFrame, MessageFooter, MessageRow, MessageStatusRow, Stack, Typo, chartColor } from "@/butler-ds";
import { useLayoutEffect, useRef, useState } from "react";
import { CartesianGrid, Line, LineChart, XAxis, YAxis } from "recharts";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { APP } from "../../round22/copy";
import { follow, script } from "../../round22/engine";
import { Guard } from "../../round22/Guard";
import { Chat, Composer, SimFrame, StatusLine, Titlebar, useSim, type SimProps } from "../../round22/parts";
import { Block, Foot, TURN, nothing } from "../../round22/turn";
import "../../round22/sim.css";
import canis from "./sky/canis.jpg";
import gemini from "./sky/gemini.jpg";
import orion from "./sky/orion.jpg";
import taurus from "./sky/taurus.jpg";
import { L } from "../../lang";

const SKY = {
  title: L("겨울 별자리", "Winter constellations"),
  ask: L("주말에 별 보러 가려고 해. 요즘 밤하늘에서 뭐가 보여?", "I want to go stargazing this weekend. What can I see in the night sky these days?"),
  askTime: L("오후 9:02", "9:02 PM"),
  text: [L("서울은 요즘 오후 5시 15분쯤 해가 지고, 저녁 7시가 넘으면 별이 잘 보입니다. 겨울 밤하늘에서 찾기 쉬운 별자리 넷을 골랐습니다.", "In Seoul the sun sets around 5:15 PM these days, and the stars come out clearly after 7. Here are four winter constellations that are easy to find.")],
  chart: { title: L("서울의 일몰", "Sunset in Seoul"), series: L("오후 5시에서 지난 시간", "Time past 5 PM"), unit: L("분", "min"), x: ["12/1", "12/15", "1/1", "1/15", "2/1", "2/15"], values: [14, 15, 24, 37, 55, 71] },
  cards: {
    title: L("겨울 대표 별자리", "Winter's best-known constellations"),
    items: [
      { title: L("오리온자리", "Orion"), facts: [L("가장 밝은 별 리겔", "Brightest star: Rigel")], text: L("남쪽 하늘에서 나란한 세 별을 찾으면 그것이 허리띠입니다. 붉은 베텔게우스와 푸른 리겔이 마주 봅니다.", "Find three stars in a row in the southern sky and you have the belt. Red Betelgeuse and blue Rigel face each other across it."), photo: orion.src },
      { title: L("황소자리", "Taurus"), facts: [L("가장 밝은 별 알데바란", "Brightest star: Aldebaran")], text: L("오리온 오른쪽 위에 있습니다. 붉은 알데바란이 황소의 눈이고, 그 너머에 플레이아데스성단이 모여 있습니다.", "Up and to the right of Orion. Red Aldebaran is the bull's eye, and the Pleiades cluster sits just beyond it."), photo: taurus.src },
      { title: L("쌍둥이자리", "Gemini"), facts: [L("가장 밝은 별 폴룩스", "Brightest star: Pollux")], text: L("오리온 왼쪽 위에 카스토르와 폴룩스가 나란히 뜹니다. 12월 중순의 유성우가 이쪽에서 퍼집니다.", "Castor and Pollux rise side by side, up and to the left of Orion. The mid-December meteor shower fans out from here."), photo: gemini.src },
      { title: L("큰개자리", "Canis Major"), facts: [L("가장 밝은 별 시리우스", "Brightest star: Sirius")], text: L("밤하늘에서 가장 밝은 별 시리우스가 있습니다. 허리띠 세 별을 이어 내려가면 닿습니다.", "Home to Sirius, the brightest star in the night sky. Follow the three belt stars down and you reach it."), photo: canis.src },
    ],
  },
  answer: { worked: L("9초", "9s"), time: L("오후 9:02", "9:02 PM") },
} as const;

const KEY = "series0";
const COLOR = CHART_COLORS[0];
const DATA = SKY.chart.x.map((x, index) => ({ x, [KEY]: SKY.chart.values[index] }));
const CONFIG = { [KEY]: { label: SKY.chart.series, color: chartColor(COLOR) } };

type Columns = "1" | "2" | "3" | "4";
/** The app's rule for an answer's card grid (useAnswerCardGrid), on the grid's own width. */
function Cards() {
  const ref = useRef<HTMLElement>(null);
  const [columns, setColumns] = useState<Columns>("4");
  useLayoutEffect(() => {
    const grid = ref.current;
    if (!grid) return undefined;
    const measure = () => {
      const width = grid.offsetWidth, gap = Number.parseFloat(getComputedStyle(grid).columnGap) || 0, count = SKY.cards.items.length;
      if (!width) return;
      let n = width < 560 ? 1 : Math.min(4, count, Math.floor((width + gap) / (168 + gap)));
      while (n > 1 && count % n === 1) n -= 1;
      setColumns(String(Math.max(1, n)) as Columns);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(grid);
    return () => observer.disconnect();
  }, []);
  return (
    <Grid columns={columns} cross="stretch" gap="sm" ref={ref}>
      {SKY.cards.items.map((item) => (
        <ItemCard facts={item.facts} key={item.title} media={<MediaFrame alt={item.title} aspect="1:1" fit="cover" placeholder src={item.photo} />} showLessLabel={TURN.showLess} showMoreLabel={TURN.showMore} text={item.text} title={item.title}
          actions={<><DoneIconButton announce={false} doneLabel={TURN.savedToLibrary} icon={<Library size="sm" />} label={TURN.saveToLibrary} onAction={nothing} /><CopyButton copiedLabel={TURN.copiedCard} label={TURN.copy} text={item.text} /></>} />
      ))}
    </Grid>
  );
}

function SkySim(props: SimProps) {
  const root = useRef<HTMLDivElement | null>(null);
  useSim(root, () => script().go(follow("a", 0, 8)).wait(200).stillHere().wait(1000).end(), props);
  return (
    <SimFrame simRef={root} size={props.size}>
      <Titlebar titles={[{ text: SKY.title }]} />
      <div className="n-carry">
        <Chat composer={<Composer lines={[]} size={props.size} />}>
          <div className="n-msg" data-side="user">
            <MessageRow footer={<MessageFooter><Typo.Text as="time" numeric="tabular">{SKY.askTime}</Typo.Text><CopyButton copiedLabel={APP.copied} label={APP.copy} text={SKY.ask} /></MessageFooter>} role="user">{SKY.ask}</MessageRow>
          </div>
          {/* Where the page's own type is larger (a phone) the turn is longer than the window: it is shown from its end. */}
          <div className="n-msg" data-k="a">
            <MessageRow role="assistant">
              <Stack gap="md">
                <Typo.Body as="div"><Stack gap="sm">{SKY.text.map((line) => <p key={line}>{line}</p>)}</Stack></Typo.Body>
                <Block title={SKY.chart.title}>
                  <Stack gap="sm">
                    <ChartLegend items={[{ key: KEY, label: SKY.chart.series, color: COLOR }]} />
                    <ChartContainer aria-label={SKY.chart.title} config={CONFIG} size="panel">
                      <LineChart accessibilityLayer data={DATA}>
                        <CartesianGrid stroke="var(--line)" vertical={false} />
                        <XAxis axisLine={false} dataKey="x" tickLine={false} /><YAxis axisLine={false} tickLine={false} unit={SKY.chart.unit} />
                        <Line dataKey={KEY} isAnimationActive={false} stroke={chartColor(COLOR)} />
                      </LineChart>
                    </ChartContainer>
                  </Stack>
                </Block>
                <Block title={SKY.cards.title}><Cards /></Block>
              </Stack>
              <Foot text={SKY.text.join(" ")} time={SKY.answer.time} worked={SKY.answer.worked} />
              <MessageStatusRow><StatusLine done label={APP.answerDone} /></MessageStatusRow>
            </MessageRow>
          </div>
        </Chat>
      </div>
    </SimFrame>
  );
}

export function SkyStill() {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} n-window s-window`} data-size="long">
      <Guard><SkySim at={99000} bar={null} onEnded={nothing} playing={false} size="long" still /></Guard>
    </div>
  );
}
