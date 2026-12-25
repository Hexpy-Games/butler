// UI behavior smoke: formulas in answers through the product conversation, offline, no model.
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "../../packages/butler-app/client/ui/node_modules/vite/dist/node/index.js";
import type { Page } from "playwright";
import { launchSmokeBrowser } from "../support/smoke-browser";
import type { MessageRecord } from "../../packages/butler-app/client/ui/src/app/types";

const evidence = process.env.BUTLER_ANSWER_EVIDENCE ?? mkdtempSync(join(tmpdir(), "app-math-ui-"));
mkdirSync(evidence, { recursive: true });
process.chdir(join(process.cwd(), "packages/butler-app/client/ui"));

const plain = "가격은 $5 and $10입니다. 코드 `\\(a_1\\)`와 `$x$`는 그대로이고 $5와 `$` 기호도 같습니다.\n\n```\n\\[ x_1 \\]\n```";
const block = "\\[\n\\underbrace{n \\cdot n \\cdots n}_{n^3\\text{번}} = \\boxed{\\frac{a}{b}}_{\\text{최종 결과}} + \\sum_{i=1}^{n} x_i^2 + \\sum_{j=1}^{m} y_j^2 + \\sum_{k=1}^{p} z_k^2 + \\sum_{l=1}^{q} w_l^2 + c_0\n\\]";
const broken = "\\(\\frac{a\\)";
const answer = ["합은 \\(a_1 + b_1\\)이고 $x^2$보다 큽니다. 가격은 $5와 $10입니다.", block, "$$\\int_0^1 x\\,dx$$", `깨진 식 ${broken}입니다.`].join("\n\n");
const streamed = "합은\n\n\\[\nx_1 + y_1";

// The streaming state has no fixture page, so the smoke mounts the product component.
const mounted = `import React from "react"; import { createRoot } from "react-dom/client";
import { MessageMarkdown } from "/src/components/conversation/MessageMarkdown.tsx";
const node = document.createElement("div"); node.id = "streamed"; document.body.append(node);
const root = createRoot(node);
export const show = (text, streaming) => root.render(<MessageMarkdown text={text} streaming={streaming} />);`;
const vite = await createServer({ server: { host: "127.0.0.1", port: 0 }, logLevel: "error", plugins: [{ name: "math-mount",
  resolveId(id) { if (id === "/math-mount.tsx") return id; }, load(id) { if (id === "/math-mount.tsx") return mounted; },
}] });
let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;
let text = plain, background = "plain";
const message = (): MessageRecord => ({ id: "answer", chat_id: "butler-client", role: "assistant", status: "delivered", text, created_at: "2026-11-02T08:00:00Z" });

async function open(page: Page, base: string, next: string, width: number, theme: string, wall: string) {
  text = next; background = wall;
  await page.setViewportSize({ width, height: 1000 });
  await page.goto(`${base}?visual=components&theme=${theme}&locale=ko`);
  const markdown = page.locator('[data-test-class="markdown-document"]');
  await markdown.waitFor();
  return markdown;
}

async function show(page: Page, value: string, streaming: boolean) {
  await page.evaluate(async ([value, streaming]) => {
    const module = await import(/* @vite-ignore */ String("/math-mount.tsx")); module.show(value, streaming);
  }, [value, streaming] as const);
  return page.locator("#streamed");
}

try {
  await vite.listen(); const base = vite.resolvedUrls!.local[0]!;
  browser = await launchSmokeBrowser();
  const context = await browser.newContext({ deviceScaleFactor: 2, reducedMotion: "reduce", locale: "ko-KR", permissions: ["clipboard-read", "clipboard-write"] });
  const page = await context.newPage();
  const errors: string[] = [], mathRequests: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("request", request => { if (/katex|mathRenderer/iu.test(request.url())) mathRequests.push(request.url()); });
  await page.route("**/*", async route => {
    const url = new URL(route.request().url());
    if (url.origin !== new URL(base).origin) return route.abort();
    const ok = (data: unknown) => route.fulfill({ json: { ok: true, data } });
    if (url.pathname === "/") {
      const response = await route.fetch();
      return route.fulfill({ response, body: (await response.text()).replace("<head>", () => `<head><script>window.butlerConversationFixture=${JSON.stringify({ messages: [message()], background }).replaceAll("<", "\\u003c")}</script>`) });
    }
    if (/^\/sessions\/[^/]+\/controls$/u.test(url.pathname)) return ok({ session_id: "butler-client", revision: 0, catalog_generation: "harness-model-catalog-v1", controls: { model: "openai/gpt-5.6-sol", reasoning_effort: "none", access_mode: "full_access", plan_mode: false } });
    if (url.pathname === "/session-queue") return ok({ queued_messages: [] });
    if (["/session-view", "/summary", "/navigation", "/events/live", "/health"].includes(url.pathname)) return ok({});
    return route.continue();
  });

  const untouched = await open(page, base, plain, 1440, "light", "plain");
  await untouched.locator("pre").waitFor();
  assert.match(await untouched.innerText(), /가격은 \$5 and \$10입니다/u, "amounts stay text");
  assert.deepEqual(await untouched.locator("code").allInnerTexts().then(all => all.map(code => code.trim())), ["\\(a_1\\)", "$x$", "$", "\\[ x_1 \\]"], "code stays code");
  assert.deepEqual(mathRequests, [], "an answer without a formula loads no math code or font");

  for (const width of [1440, 390]) for (const theme of captureCells(["light", "dark"])) for (const wall of captureCells(["plain", "wallpaper"])) {
    const markdown = await open(page, base, answer, width, theme, wall);
    await markdown.locator(".katex").first().waitFor();
    assert.equal(await markdown.locator(".katex").count(), 4, "all four delimiters render");
    assert.equal(await markdown.locator(".katex-display").count(), 2);
    assert.equal(await markdown.locator("em").count(), 0, "underscores never become emphasis");
    const shown = await markdown.innerText();
    assert(shown.includes("가격은 $5와 $10입니다.") && shown.includes(`깨진 식 ${broken}입니다.`), "amounts and a broken formula stay as written");
    const [first] = await markdown.locator("[data-math-source]:has(.katex-display)").evaluateAll(nodes => nodes.map(node => node.scrollWidth - node.clientWidth));
    assert(await markdown.evaluate(node => node.scrollWidth <= node.clientWidth), "a wide formula never widens the answer");
    if (width === 390) assert(first! > 0, "a wide formula scrolls inside its own frame");
    if (smokeCapture) {
      await page.evaluate(() => document.fonts.ready);
      await page.screenshot({ path: join(evidence, `math-${width}-${theme}-${wall}.png`) });
    }
  }

  const markdown = await open(page, base, answer, 1440, "light", "plain");
  await markdown.locator(".katex").first().waitFor();
  await markdown.evaluate(node => getSelection()!.selectAllChildren(node));
  if (smokeCapture) await page.screenshot({ path: join(evidence, "math-selected.png") });
  await page.keyboard.press("ControlOrMeta+C");
  // A selection's blank lines follow the layout, so only the lines with text are compared.
  const lines = (value: string) => value.split("\n").filter(Boolean);
  assert.deepEqual(lines(await page.evaluate(() => navigator.clipboard.readText())), lines(answer), "a copied selection keeps the source");
  await page.evaluate(() => navigator.clipboard.writeText(""));
  await markdown.hover();
  await page.getByRole("button", { name: "답변 복사", exact: true }).first().click();
  await page.waitForFunction(async () => await navigator.clipboard.readText() !== "");
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), answer, "the copy button keeps the source");

  const stream = await show(page, streamed, true);
  await stream.getByText("x_1 + y_1").waitFor();
  assert((await stream.innerText()).includes("\\["), "an open formula shows its source");
  assert.equal(await stream.locator(".katex, em").count(), 0);
  if (smokeCapture) await stream.screenshot({ path: join(evidence, "math-streaming.png") });
  await show(page, `${streamed}\n\\]\n\n다음`, true);
  await stream.locator(".katex-display").waitFor();
  assert.deepEqual(errors, []);
  console.log(JSON.stringify({ ok: true, evidence: smokeCapture ? evidence : undefined }));
} finally {
  await browser?.close();
  await vite.close();
}
