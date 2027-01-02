/** Behaviour of single first-run screens and of the landing that only the rendered App can show. */
import { strict as assert } from "node:assert";
import type { Page } from "playwright";
import { getAppCopy } from "../../packages/butler-i18n/src/index";
import { waitBrowser } from "./browser-agent-app";
import type { firstRunStub } from "./first-run-stub";
import { settleFirstRun } from "./first-run-visual";
import { recordLanding } from "./landing-frames";
import { answer, atScreen, passWelcome, press, question, type FirstRunCopy } from "./first-run-screens";
import type { NativeAppServerHandle } from "./native-app-server";

type Stub = Awaited<ReturnType<typeof firstRunStub>>;

/**
 * The name screen of a fresh run: consent before it has no name, Next needs one, a failed save keeps the screen and the
 * text, Back keeps the text, a reload asks again, and only Next stores it.
 */
export async function nameRules(page: Page, copy: FirstRunCopy, server: NativeAppServerHandle, stub: Stub, name: string) {
  const stored = async () => (await server.api<{ profile: { principal_name: string; preferred_address: string } }>("/personalization")).profile;
  const field = page.locator("#first-run-name"), next = page.locator("#first-run-name-next");
  const toName = async () => {
    await atScreen(page, "consent");
    assert.equal(await page.locator("#first-run-consent-title").innerText(), copy.consentTitle(""), "consent has no name");
    await press(page, copy.agree);
    await atScreen(page, "name");
  };
  await passWelcome(page, copy);
  await toName();
  stub.state.writes.length = 0;
  for (const blank of ["", "   "]) {
    await field.fill(blank);
    assert(await next.isDisabled(), "Next needs a name");
    await field.press("Enter");
  }
  await afterWrites(page);
  assert(!stub.state.writes.includes("PATCH /personalization"), "Enter saves no blank name");
  assert.equal(await page.locator("[data-first-run-screen]").getAttribute("data-first-run-screen"), "name", "Enter needs a name too");
  // The harness starts with a registered model, so a reload resumes the saved connection: still at the name.
  await page.reload();
  await atScreen(page, "name");
  await field.fill(name);
  stub.state.failProfile = true;
  await next.click();
  await page.getByText(copy.memoryChoice.saveFailed, { exact: true }).waitFor();
  stub.state.failProfile = false;
  await page.locator("#first-run-name-next:not(:disabled)").waitFor();
  assert.equal(await field.inputValue(), name, "a failed save keeps what was typed");
  assert.equal((await stored()).principal_name, "");
  await press(page, copy.back);
  await toName();
  assert.equal(await field.inputValue(), name, "Back keeps what was typed");
  await field.press("Enter");
  await atScreen(page, "memory");
  const { principal_name, preferred_address } = await stored();
  assert.deepEqual({ principal_name, preferred_address }, { principal_name: name, preferred_address: "" });
}

/**
 * A saved connection without a stored name: leaving the wait for the AI list still asks for the name before going on,
 * and the run then goes forward from there.
 */
export async function resumeNameless(page: Page, copy: FirstRunCopy, server: NativeAppServerHandle, stub: Stub, name: string) {
  await server.api("/personalization", { method: "PATCH", body: JSON.stringify({ profile: { principal_name: "" } }) });
  stub.state.readiness = "preparing";
  await page.reload();
  await page.getByRole("heading", { name: copy.finishing, exact: true }).waitFor();
  await press(page, copy.back);
  await page.locator("#first-run-connect-title").waitFor();
  stub.state.readiness = "ready";
  await press(page, copy.next);
  await atScreen(page, "name");
  await page.locator("#first-run-name").fill(name);
  await press(page, copy.next);
  await atScreen(page, "memory");
  await press(page, copy.next);
  await page.locator("#first-run-connect-title").waitFor();
  await press(page, copy.next);
  await atScreen(page, "import");
  await page.reload();
  await atScreen(page, "learn");
}

/** A failed preparation is content: as wide as the step's column and above the footer's action, never beside it. */
export async function failureFillsColumn(page: Page) {
  const viewport = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  await settleFirstRun(page);
  const notice = (await page.locator('[data-test-class="first-run-prep-failed"]').boundingBox())!;
  const column = (await question(page).boundingBox())!, start = (await page.locator("#first-run-start").boundingBox())!;
  assert(notice.width >= column.width - 1, `the failure notice spans the column: ${notice.width} of ${column.width}`);
  assert(notice.y + notice.height <= start.y, "the failure notice sits above the footer");
  await page.setViewportSize(viewport);
}

/**
 * On a narrow consent the working line is one line, and turning ready moves neither it nor the actions. `reset` starts a
 * fresh setup in the given language.
 */
export async function consentStatusStaysPut(page: Page, stub: Stub, reset: (language: "ko" | "en") => Promise<unknown>) {
  const viewport = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  for (const language of ["ko", "en"] as const) {
    const copy = getAppCopy(language === "ko" ? "ko-KR" : "en-US").firstRun;
    await reset(language);
    stub.state.readiness = "preparing";
    await page.reload();
    await page.locator("#first-run-language").selectOption(language);
    await passWelcome(page, copy);
    await atScreen(page, "consent");
    const line = question(page).locator('[data-test-class="first-run-prep"]');
    await line.filter({ hasText: "/" }).waitFor();
    const measure = async () => {
      await settleFirstRun(page);
      const actions = [copy.back, copy.decline, copy.agree].map((name) => question(page).getByRole("button", { name, exact: true }));
      return {
        lines: await line.evaluate((node) => node.getBoundingClientRect().height / parseFloat(getComputedStyle(node).lineHeight)),
        tops: await Promise.all([line, ...actions].map(async (node) => (await node.boundingBox())!.y)),
      };
    };
    const working = await measure();
    assert(working.lines < 1.5, `${language}: the working line is one line, not ${working.lines}`);
    stub.state.readiness = "ready";
    await line.filter({ hasText: copy.prepReady }).waitFor();
    const ready = await measure();
    assert(ready.tops.every((top, index) => Math.abs(top - working.tops[index]!) <= 1),
      `${language}: nothing moves when ready: ${JSON.stringify([working.tops, ready.tops])}`);
  }
  await page.setViewportSize(viewport);
}

/** A pick made while the one before it is still saving wins: saves run in turn and the screen moves once. */
export async function pickAhead(page: Page, copy: FirstRunCopy, server: NativeAppServerHandle, stub: Stub) {
  await atScreen(page, "learn");
  stub.state.holdProfile = true;
  await answer(page, copy.learnYes);
  await waitBrowser(async () => stub.state.heldProfile === 1, "the first answer is being saved");
  await answer(page, copy.learnNo);
  assert.equal(await page.locator("[data-first-run-screen]").getAttribute("data-first-run-screen"), "learn", "no move before the save");
  stub.state.holdProfile = false;
  await atScreen(page, "place");
  await waitBrowser(async () => (await server.api<{ profiling: { mode: string } }>("/personalization")).profiling.mode === "off", "the last pick is stored");
  await press(page, copy.back);
  await atScreen(page, "learn");
  assert.equal(await question(page).getByRole("radio", { name: copy.learnNo }).getAttribute("aria-checked"), "true", "the last pick shows");
}

/** The tone question keeps its title and cards while the example line follows the name and the tone. */
export async function toneLine(page: Page) {
  const copies = getAppCopy("ko-KR");
  const speech = copies.settings.personaPresetSpeech["neko-servant"]!;
  const title = question(page).locator("h1");
  const cards = async () => {
    await page.mouse.move(0, 0);
    await settleFirstRun(page);
    return question(page).locator("[data-tone]").evaluateAll((nodes) => nodes.map((node) => {
      const box = node.getBoundingClientRect();
      return [box.x, box.y, box.width, box.height];
    }));
  };
  const before = { title: await title.innerText(), cards: await cards() };
  await question(page).getByRole("textbox", { name: copies.firstRun.botLabel, exact: true }).fill("모카");
  await question(page).locator('[data-tone="neko-servant"]').click();
  assert.equal(await question(page).locator('[data-said="true"]').innerText(), `“${speech.line("모카", "지수 님")}”`);
  assert.equal(await title.innerText(), before.title, "the title stays");
  assert.deepEqual(await cards(), before.cards, "the cards stay where they were");
  await question(page).locator('[data-tone="butler"]').click();
  await question(page).getByRole("textbox", { name: copies.firstRun.botLabel, exact: true }).fill("");
}

/** Leaving a form while its check runs: the late answer saves, registers and changes nothing. */
export async function backWhileChecking(page: Page, copy: FirstRunCopy, server: NativeAppServerHandle, stub: Stub) {
  const openai = page.locator('[data-card-id="openai"]');
  await page.locator('[aria-controls="first-run-more-providers"]').click();
  await openai.click();
  await page.locator("#first-run-api-key").fill("stub-api-key-for-smoke");
  await atScreen(page, "import");
  await press(page, copy.back);
  await atScreen(page, "connect");
  await press(page, copy.back);
  await openai.click();
  await leaveWhileHeld(page, copy, stub, "holdVerify", "/setup/credentials/verify",
    () => page.locator("#first-run-api-key").fill("stub-api-key-for-smoke-again"));
  assert.equal(await openai.getAttribute("aria-current"), "true", "OpenAI is still the connection");
  await question(page).getByRole("button", { name: copy.next, exact: true }).waitFor();

  await page.locator('[data-card-id="other"]').click();
  const catalog = await server.api<{ registered_models: { model_ref: string; server_url?: string }[] }>("/model-catalog");
  await page.locator("#first-run-server-url").fill(catalog.registered_models.find((model) => model.model_ref === "local/stub")!.server_url!);
  await leaveWhileHeld(page, copy, stub, "holdDiscover", "/model-catalog/local/discover", () => press(page, copy.customConnect));
}

/** A save reaches the server some bridge calls later: two reads on that path, started after it, arrive after it. */
async function afterWrites(page: Page) {
  await page.evaluate(async () => {
    const bridge = (window as unknown as { butlerApp: { getPersonalization(): Promise<unknown> } }).butlerApp;
    await bridge.getPersonalization();
    await bridge.getPersonalization();
  });
}

/** Starts a check, presses Back while it is held, and lets its answer reach the App. */
async function leaveWhileHeld(page: Page, copy: FirstRunCopy, stub: Stub, hold: "holdVerify" | "holdDiscover", path: string, start: () => Promise<unknown>) {
  const held = stub.state.held;
  stub.state[hold] = true;
  await start();
  await waitBrowser(async () => stub.state.held > held, "the check is running");
  await press(page, copy.back);
  await page.locator("#first-run-connect-title").waitFor();
  stub.state.writes.length = 0;
  const answered = page.waitForResponse((response) => response.url().includes(path) && response.request().method() === "POST");
  stub.state[hold] = false;
  await (await answered).finished();
  // Whatever the App does with an answer starts before it next paints.
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await afterWrites(page);
  assert.equal(await page.locator("#first-run-connect-title").count(), 1, "the list stays");
  assert.deepEqual(stub.state.writes.filter((write) => /^POST \/(credentials|model-catalog\/(registered-models|local-models))$|^PATCH \/settings$/.test(write)), [],
    "nothing saved or registered after Back");
}

type Landing = { frames: number; bare: number; carried: boolean; titles: string[]; done: boolean; gaps: string[] };

/**
 * Presses Start on the last screen and watches every frame until 버틀러's conversation has settled: the page always has
 * a Butler mark loaded and visible, the movement carries it, the title it arrives with never changes, and the painted
 * window never goes dark.
 */
export async function land(page: Page, copy: FirstRunCopy, title: string) {
  await page.evaluate(() => {
    const state = window as unknown as { nativeFrame: typeof requestAnimationFrame; landing: Landing };
    const seen: Landing = state.landing = { frames: 0, bare: 0, carried: false, titles: [], done: false, gaps: [] };
    const shows = (node: Element) => {
      const box = node.getBoundingClientRect();
      if (!box.width || !box.height || node instanceof HTMLImageElement && !node.naturalWidth) return false;
      for (let at: Element | null = node; at; at = at.parentElement) {
        const style = getComputedStyle(at);
        if (style.display === "none" || style.visibility === "hidden" || Number(style.opacity) === 0) return false;
      }
      return true;
    };
    const sample = () => {
      const marks = document.querySelectorAll('[data-first-run-screen] [data-setup-mark], [data-test-class="new-chat-empty-state"] [data-slot$="title-icon"] img');
      seen.frames += 1;
      if (![...marks].some(shows)) {
        seen.bare += 1;
        // What was there instead, for the report.
        seen.gaps.push(JSON.stringify({ frame: seen.frames, width: innerWidth, landing: document.documentElement.dataset.setupLanding ?? null,
          marks: [...marks].map((node) => [node.tagName, Math.round(node.getBoundingClientRect().width), node instanceof HTMLImageElement ? node.complete && node.naturalWidth : null]) }));
      }
      const heading = document.querySelector('[data-test-class="new-chat-empty-state"] h2')?.textContent;
      if (heading !== undefined && heading !== null && !seen.titles.includes(heading)) seen.titles.push(heading);
      if (document.getAnimations().some((animation) => (animation.effect as KeyframeEffect | null)?.pseudoElement === "::view-transition-group(butler-mark)")) seen.carried = true;
      if (!seen.done) state.nativeFrame(sample);
    };
    sample();
  });
  const checkBrightness = await recordLanding(page);
  // A screen saved by an earlier workspace must not take the landing's place.
  assert(await page.evaluate(() => {
    const bridge = (window as unknown as { butlerApp: { writeCachedAppUiState(input: unknown): Promise<{ ok: boolean }> | { ok: boolean } } }).butlerApp;
    const snapshot = { schema: "butler.app-ui-state.v1", cached_at: new Date().toISOString(), active_session_id: "draft:chat", left_open: false };
    return Promise.resolve(bridge.writeCachedAppUiState({ snapshot })).then((result) => result.ok);
  }), "an earlier saved screen is left");
  await press(page, copy.readyStart);
  await page.locator('[data-test-class="new-chat-suggestion"]').nth(3).waitFor();
  await page.waitForFunction(() => !document.documentElement.dataset.setupLanding);
  // A late read would swap the title after the movement.
  await page.waitForTimeout(2000);
  const seen = await page.evaluate(() => {
    const state = (window as unknown as { landing: Landing }).landing;
    state.done = true;
    return state;
  });
  assert(seen.frames > 0 && seen.bare === 0, `a Butler mark loaded and visible in the page at every frame: ${JSON.stringify(seen)}`);
  assert(seen.carried, "the movement carries the mark");
  assert.deepEqual(seen.titles, [title], "the title never changes");
  await checkBrightness();
  return seen.frames;
}

/** The run lands in 버틀러's conversation with the list column hidden. */
export async function assertButlerConversation(page: Page) {
  assert.equal(await page.locator('[data-test-class~="rail-butler"]').getAttribute("aria-current"), "page");
  assert.equal(await page.locator('[data-test-class="mac-window"]').getAttribute("data-left-open"), "false", "list column hidden");
}

/**
 * The four first cards, one press of each kind: connecting mail opens its settings, a template fills the composer,
 * the other sends to 버틀러. With a mail account the mail card is gone.
 */
export async function firstCards(page: Page, server: NativeAppServerHandle, stub: Stub) {
  const copy = getAppCopy("ko-KR");
  const cards = page.locator('[data-test-class="new-chat-suggestion"]');
  assert.equal(await cards.count(), 4);
  assert(await cards.evaluateAll((nodes) => nodes.every((node) => {
    const box = node.getBoundingClientRect(), rail = node.closest('[data-test-class="new-chat-suggestion-rail"]')!.getBoundingClientRect();
    return box.left >= rail.left - 1 && box.right <= rail.right + 1 && box.right <= innerWidth && box.bottom <= innerHeight;
  })), "all four cards fit");
  const mail = copy.briefing.mailSuggestion.title;
  const card = (title: string) => cards.filter({ hasText: title }).getByRole("button");
  const template = copy.briefing.general.suggestions.find((entry) => entry.id === "summarize-document")!;
  const sending = copy.briefing.general.suggestions.find((entry) => entry.id === "organize-download-folder")!;
  const opened = page.context().waitForEvent("page");
  await card(mail).click();
  const settings = await opened;
  await settings.locator('[data-settings-section-id="mail"]').waitFor();
  await settings.close();
  await card(template.title).click();
  const editor = page.locator('[contenteditable="true"]');
  await editor.filter({ hasText: template.text.trim() }).waitFor();
  const calls = server.stubModelCalls.length;
  assert.equal(calls, 0, "nothing was sent before the sending card");
  stub.state.mail = true;
  await page.reload();
  await page.locator('[data-test-class~="rail-butler"]').click();
  await cards.nth(3).waitFor();
  assert.equal(await cards.filter({ hasText: mail }).count(), 0, "no mail card once mail is connected");
  stub.state.mail = false;
  await card(sending.title).click();
  await page.locator('[data-test-class="new-chat-empty-state"]').waitFor({ state: "detached" });
  await page.getByText(sending.text, { exact: true }).first().waitFor();
  await waitBrowser(async () => server.stubModelCalls.length > calls, "the card's text reached 버틀러");
  await assertButlerConversation(page);
}
