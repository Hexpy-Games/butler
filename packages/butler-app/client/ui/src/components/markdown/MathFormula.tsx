import { createContext, useContext, useEffect, useMemo, useState } from "react";
import type { Components } from "react-markdown";
import { MarkdownMathBlock } from "@/butler-ds";

type RenderMath = typeof import("./mathRenderer").renderMath;

let loaded: RenderMath | null = null;

async function loadMathRenderer(): Promise<RenderMath> {
  loaded ??= (await import("./mathRenderer")).renderMath;
  return loaded;
}

/** KaTeX, its styles and its fonts load with the first formula shown. */
function useMathRenderer(needed: boolean): RenderMath | null {
  const [render, setRender] = useState<RenderMath | null>(() => loaded);
  useEffect(() => {
    if (!needed || render) return;
    let cancelled = false;
    void loadMathRenderer().then((next) => {
      if (!cancelled) setRender(() => next);
    }).catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [needed, render]);
  return needed ? render : null;
}

/** True where the math fonts cannot load, such as the PDF export: formulas stay source text. */
export const MathAsSource = createContext(false);

interface MathFormulaProps { source: string; value: string; display: boolean; closed: boolean }

/** A formula; its source shows while it streams in, before the renderer loads and when it is not valid TeX. */
function MathFormula({ source, value, display, closed }: MathFormulaProps) {
  const asSource = useContext(MathAsSource);
  const render = useMathRenderer(closed && !asSource);
  const html = useMemo(() => render?.(value, display) ?? null, [render, value, display]);
  const content = html === null ? { children: source } : { dangerouslySetInnerHTML: { __html: html } };
  return display
    ? <MarkdownMathBlock data-math-source={source} {...content} />
    : <span data-math-source={source} {...content} />;
}

/** react-markdown renderers for the elements remarkMath makes. */
export const MATH_COMPONENTS = { "math-formula": MathFormula } as Components;
