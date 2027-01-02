import { useRef } from "react";
import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStory } from "../../showcase";
import { cn } from "../../lib/utils";
import { tintedGlassSurfaceClassName } from "../TintedGlass";
import { Typo } from "../Typo";
import { LiquidGlassLens, liquidGlassSurfaceClassName } from "./index";
import styles from "./LiquidGlass.showcase.module.css";

export const meta: ShowcaseMeta = {
  title: "LiquidGlass",
  category: "Layout",
  tags: ["surface", "glass", "liquid glass", "lens", "refraction", "composer"],
  status: "beta",
};

const copy = {
  "en-US": {
    behind: "Messages keep scrolling behind the composer while you type. The rim bends the letters that pass under it, and the middle keeps them quiet. ",
    one: "One line", nine: "Grown to nine lines: the corners and the rim stay the same.", off: "Without a lens: tinted glass",
  },
  "ko-KR": {
    behind: "입력하는 동안에도 메시지는 컴포저 뒤에서 계속 스크롤됩니다. 가장자리를 지나는 글자는 휘어 보이고 가운데는 흐리게 가라앉습니다. ",
    one: "한 줄", nine: "아홉 줄로 늘어난 상태: 모서리와 테두리는 그대로입니다.", off: "렌즈가 없는 브라우저: 틴티드 글래스",
  },
} as const;

function Surface({ lines, label, lens = true }: { lines: 1 | 9; label: string; lens?: boolean }) {
  const surface = useRef<HTMLDivElement>(null);
  return (
    <>
      <div ref={surface} className={cn(tintedGlassSurfaceClassName, lens && liquidGlassSurfaceClassName, styles.surface)} data-lines={lines} data-radius="composer">
        <Typo.Body>{label}</Typo.Body>
      </div>
      {lens ? <LiquidGlassLens surface={surface} /> : null}
    </>
  );
}

function Stage({ locale }: ShowcaseRenderContext) {
  const text = copy[locale];
  return (
    <div className={styles.stage}>
      <div className={styles.text} aria-hidden="true">{text.behind.repeat(24)}</div>
      <span className={styles.mark} aria-hidden="true" />
      <Surface lines={1} label={text.one} />
      <Surface lines={9} label={text.nine} />
      <Surface lines={1} label={text.off} lens={false} />
    </div>
  );
}

export const stories: ShowcaseStory[] = [
  { name: "One line, nine lines, no lens", widths: ["375", "app", "wide"], render: (context) => <Stage {...context} /> },
];
