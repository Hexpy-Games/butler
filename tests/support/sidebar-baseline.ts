import type { Page } from "playwright";

const card = '[data-slot="adaptive-shell-workspace"] :is([data-slot="adaptive-shell-card"], [data-slot="adaptive-shell-split-chat"])';
const place = '[data-slot="adaptive-shell-rail"] [aria-current="page"]';

/**
 * The list's rows start on the same line as the content card's top edge, and
 * the place on screen keeps its fill on the rail, in light and dark. Call it
 * while a listed place is open (a new chat).
 */
export async function assertSidebarBaseline(page: Page, shell: string): Promise<void> {
  const original = await page.locator(shell).getAttribute("class");
  const check = async (state: string, theme: string) => {
    const facts = await page.evaluate(({ card, place }) => {
      const active = document.querySelector<HTMLElement>(place);
      const content = [...document.querySelectorAll<HTMLElement>(card)].find((node) => node.getBoundingClientRect().height > 0);
      return {
        fill: active && getComputedStyle(active).backgroundColor,
        listTop: document.querySelector('[data-test-class="sidebar-scroll-frame"]')?.getBoundingClientRect().top,
        cardTop: content?.getBoundingClientRect().top,
      };
    }, { card, place });
    if (facts.listTop === undefined || facts.cardTop === undefined || !facts.fill || facts.fill === "rgba(0, 0, 0, 0)" ||
      Math.abs(facts.listTop - facts.cardTop) > 1.5) {
      throw new Error(`the list (${state}, ${theme}) should start level with the content card: ${JSON.stringify(facts)}`);
    }
  };
  try {
    for (const theme of ["light", "dark"]) {
      await page.locator(shell).evaluate((root, theme) => {
        root.classList.remove("theme-system", "theme-light", "theme-dark");
        root.classList.add(`theme-${theme}`);
      }, theme);
      await page.mouse.move(900, 450);
      await check("selected", theme);
      await page.locator(place).hover();
      await check("hover", theme);
    }
  } finally {
    await page.locator(shell).evaluate((root, value) => root.setAttribute("class", value ?? ""), original);
    await page.mouse.move(900, 450);
  }
}
