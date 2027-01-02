import type { Page } from "playwright";
import { contrastRatio, flatten, parseColor, type Rgba } from "../../packages/butler-app/client/ui/src/libs/design-system/viewer/foundations/contrast.ts";

/** Let initial theme transitions finish before measuring the painted screen. */
export async function settleFirstRun(page: Page) {
  await page.waitForFunction(() => {
    const root = document.querySelector("[data-first-run-screen]");
    // A leaving question is a copy in an inert layer until it has gone.
    return root && !root.querySelector('[data-intro="pending"], [data-intro="play"], [data-moving], [inert][aria-hidden="true"] > *')
      && root.getAnimations({ subtree: true }).every((animation) =>
      animation.effect?.getComputedTiming().iterations === Infinity || animation.playState !== "running");
  });
  await page.evaluate(() => document.fonts.ready);
}

/** Audit every rendered text node, including text below the scroll fold. */
export async function assertFirstRunContrast(page: Page) {
  await settleFirstRun(page);
  const nodes = await page.locator("[data-first-run-screen]").evaluate((root) => {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const result: Array<{ text: string; color: string; backgrounds: string[]; size: number; weight: number; opacity: number }> = [];
    while (walker.nextNode()) {
      const node = walker.currentNode;
      const element = node.parentElement!;
      if (!node.textContent?.trim() || element.closest('option, script, style, [aria-hidden="true"]')) continue;
      const range = document.createRange();
      range.selectNode(node);
      if (!range.getBoundingClientRect().width) continue;
      const style = getComputedStyle(element);
      if (style.visibility !== "visible") continue;
      const backgrounds: string[] = [];
      let opacity = 1;
      for (let ancestor: Element | null = element; ancestor; ancestor = ancestor.parentElement) {
        const paint = getComputedStyle(ancestor);
        opacity *= Number(paint.opacity);
        backgrounds.push(paint.backgroundColor);
      }
      if (!opacity) continue;
      result.push({ text: node.textContent.trim(), color: style.color, backgrounds,
        size: parseFloat(style.fontSize), weight: parseInt(style.fontWeight), opacity });
    }
    return result;
  });
  if (!nodes.length) throw new Error("No first-run text audited");
  let minimum = Infinity;
  for (const node of nodes) {
    let background: Rgba = { r: 0, g: 0, b: 0, a: 0 };
    for (const paint of node.backgrounds) {
      const parsed = parseColor(paint);
      if (!parsed) throw new Error(`Unparsed background: ${paint}`);
      background = flatten(background, parsed);
      if (background.a === 1) break;
    }
    if (background.a !== 1) throw new Error(`Text has no opaque surface: ${node.text}`);
    const foreground = parseColor(node.color);
    if (!foreground) throw new Error(`Unparsed foreground: ${node.color}`);
    const ratio = contrastRatio({ ...foreground, a: foreground.a * node.opacity }, background);
    const required = node.size >= 24 || (node.size >= 18.66 && node.weight >= 700) ? 3 : 4.5;
    if (ratio < required) throw new Error(`Contrast ${ratio.toFixed(2)} < ${required}: ${node.text} (${node.color}, ${JSON.stringify(background)}, opacity ${node.opacity})`);
    minimum = Math.min(minimum, ratio);
  }
  return { nodes: nodes.length, minimum };
}

/** The stage has no card: the question and its answers share one left edge and nothing runs off the window. */
export async function assertFirstRunLayout(page: Page) {
  await settleFirstRun(page);
  const step = page.locator('[data-test-class="setup-wizard-content"]');
  if (await step.count() !== 1) throw new Error("Expected one question");
  const valid = await step.evaluate((node) => {
    const left = node.getBoundingClientRect().left;
    const right = node.getBoundingClientRect().right;
    // The footer reaches into the gutter so that Back's label lines up.
    const rows = [...node.children].filter((child) => !getComputedStyle(child).marginInlineStart.startsWith("-"));
    return rows.every((child) => {
      const box = child.getBoundingClientRect();
      return Math.abs(box.left - left) < 1 && box.right <= right + 1;
    }) && document.documentElement.scrollWidth <= innerWidth;
  });
  if (!valid) throw new Error("Content edges differ or page overflows");
}
