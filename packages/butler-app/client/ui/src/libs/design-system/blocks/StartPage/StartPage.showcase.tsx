import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStory } from "../../showcase";
import { Box } from "../../components/Box";
import { Button } from "../../components/Button";
import { ButlerThinkingMark } from "../../components/ButlerThinkingMark";
import { ICONS } from "../TabStrip/TabStrip.demo";
import clouds from "../Wallpaper/modules/butler.photo-clouds/photo.jpg";
import daisies from "../Wallpaper/modules/butler.photo-daisies/photo.jpg";
import { StartGrid, StartPage, StartSection, StartSiteTile } from "./StartPage";
import { StartPageCard } from "./StartPageCard";

export const meta: ShowcaseMeta = {
  title: "StartPage",
  category: "Browser",
  tags: ["browser", "shortcuts", "previews", "history"],
  status: "beta",
};

const copy = {
  "en-US": {
    continueWith: "Continue", found: "Pages Butler found", history: "History", folder: "Travel",
    titles: ["Cloud atlas", "Spring wildflowers", "Rail timetable", "Coastal walks"],
    notes: ["The cloud atlas explains how to identify cloud types.", "This field guide lists flowers by season.", "The trail guide includes access by train."],
    chat: "Weekend plans", age: "4 minutes ago",
  },
  "ko-KR": {
    continueWith: "이어서 보기", found: "버틀러가 찾은 페이지", history: "기록", folder: "여행",
    titles: ["구름 도감", "봄 야생화", "열차 시간표", "해안 산책로"],
    notes: ["구름 도감에 구름의 종류를 구별하는 방법이 나옵니다.", "야생화 안내서에 계절별로 피는 꽃이 나옵니다.", "산책로 안내에 열차로 가는 방법이 나옵니다."],
    chat: "주말 계획", age: "4분 전",
  },
};

const pages = [
  { host: "weather.example", iconSrc: ICONS.docs, previewSrc: clouds },
  { host: "garden.example", iconSrc: ICONS.shop, previewSrc: daisies },
  { host: "rail.example", iconSrc: ICONS.mail },
  { host: "trails.example", iconSrc: ICONS.map, previewSrc: clouds },
];
const noop = () => undefined;

function Demo({ locale, sparse = false }: ShowcaseRenderContext & { sparse?: boolean }) {
  const text = copy[locale];
  return <StartPage sparse={sparse}>
    <StartSection><StartGrid kind="tiles">
      <StartSiteTile title={text.titles[0]!} iconSrc={ICONS.docs} onOpen={noop} />
      <StartSiteTile title={text.titles[1]!} iconSrc={ICONS.shop} onOpen={noop} />
      <StartSiteTile title={text.folder} folder={[{ name: text.titles[2]!, icon: ICONS.mail }, { name: text.titles[3]!, icon: ICONS.map }]} onOpen={noop} />
    </StartGrid></StartSection>
    {!sparse && <>
      <StartSection title={text.continueWith} action={<Button size="xs" variant="ghost" onClick={noop}>{text.history}</Button>}>
        <StartGrid kind="pages">{pages.map((page, index) => <StartPageCard key={page.host} {...page} title={text.titles[index]!} age={text.age} onOpen={noop} />)}</StartGrid>
      </StartSection>
      <StartSection title={text.found} mark={<ButlerThinkingMark state="idle" size="md" />}>
        <StartGrid kind="finds">{[0, 1, 3].map((index, note) => <StartPageCard key={index} {...pages[index]!} size="lg" title={text.titles[index]!}
          note={text.notes[note]} source={{ label: text.chat, onOpen: noop }} onOpen={noop} />)}</StartGrid>
      </StartSection>
    </>}
  </StartPage>;
}

export const stories: ShowcaseStory[] = [
  { name: "Full", render: (context) => <Demo {...context} /> },
  { name: "No preview", render: ({ locale }) => (
    <StartPage><StartSection title={copy[locale].continueWith}><StartGrid kind="pages">
      <StartPageCard {...pages[2]!} title={copy[locale].titles[2]!} age={copy[locale].age} onOpen={noop} />
    </StartGrid></StartSection></StartPage>
  ) },
  { name: "First run", render: (context) => <Demo {...context} sparse /> },
  { name: "Dark", render: (context) => <div className="theme-dark"><Box surface="base"><Demo {...context} /></Box></div> },
];
