import { strict as assert } from "node:assert";
import { clickAnswer, evaluateBoolean, evaluateString, waitForExpression, waitForHeading, type CdpClient } from "./first-run-cdp";

const enabledReply = "document.querySelector('#first-run-reply-language')?.disabled === false";
const workspace = "!document.querySelector('[data-test-class=first-run-setup]') && Boolean(document.querySelector('[data-test-class=workspace]'))";
const profileBuilding = "Boolean(document.querySelector('[data-first-run-screen=learn]'))";

/** Profile building, the weather city and the fork, ending on the last screen. */
export async function walkToReady(client: CdpClient): Promise<void> {
  await waitForHeading(client, "대화하면서 어떤 분인지 알아가도 될까요?");
  await clickAnswer(client, "네, 좋아요");
  await waitForExpression(client, "Boolean(document.querySelector('[data-first-run-screen=place]'))", "weather city");
  await clickAnswer(client, "지금은 정하지 않을게요");
  await waitForExpression(client, "Boolean(document.querySelector('[data-first-run-screen=fork]'))", "the fork");
  await clickAnswer(client, "건너뛰기");
  await waitForHeading(client, "지수 님, 준비를 마쳤습니다");
}

/** On the last screen: `walk` gets back there after the reload that resumes a saved connection. */
export async function chooseReplyLanguage(client: CdpClient, walk: () => Promise<void>): Promise<string> {
  const initial = JSON.parse(await evaluateString(client, `window.butlerApp.getPersonalization().then((result) => { if (result?.ok !== true) throw new Error("getPersonalization failed: " + result?.error?.code); return JSON.stringify(result.data); })`));
  const preselected = () => evaluateString(client, "document.querySelector('#first-run-reply-language')?.value");
  assert.equal(initial.response_language_explicit, false, "derived default is not explicit");
  assert.equal(await preselected(), "ko", "a reply language nobody picked starts from the screen's language");
  await reloadInto(client, profileBuilding, "a saved connection resumes without reconnecting");
  await walk();
  await waitForExpression(client, enabledReply, "reply language again");
  assert.equal(await preselected(), "ko");
  const chosen = "en";
  assert(await evaluateBoolean(client, `(() => {
    const select = document.querySelector('#first-run-reply-language');
    select.value = ${JSON.stringify(chosen)};
    select.dispatchEvent(new Event('change', { bubbles: true }));
    return select.value === ${JSON.stringify(chosen)};
  })()`), "nondefault reply language selected");
  const original = JSON.parse(await evaluateString(client, "JSON.stringify({ width: innerWidth, height: innerHeight, deviceScaleFactor: devicePixelRatio, mobile: false })"));
  try {
    for (const width of [320, 375, 390, 430, 768, 1280]) {
      await client.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
      assert(await evaluateBoolean(client, "document.documentElement.scrollWidth <= innerWidth"), `last screen overflow at ${width}`);
    }
  } finally {
    await client.send("Emulation.setDeviceMetricsOverride", original);
  }
  return chosen;
}

export async function verifyReplyLanguageSaved(client: CdpClient, chosen: string): Promise<void> {
  await waitForExpression(client, "Boolean(document.querySelector('[contenteditable=true]'))", "first chat editor");
  const read = () => evaluateString(client, `window.butlerApp.getPersonalization().then((result) => { if (result?.ok !== true) throw new Error("getPersonalization failed: " + result?.error?.code); return JSON.stringify(result.data); })`).then(JSON.parse);
  const saved = await read();
  assert.equal(saved.response_language, chosen, "reply choice persisted through the gateway personalization API");
  assert.equal(saved.response_language_explicit, true, "reply choice persisted explicitly");
  for (const language of ["en", "ko"]) {
    assert(await evaluateBoolean(client, `window.butlerApp.updateSettings({ language: ${JSON.stringify(language)} }).then(result => result.ok !== false)`), "interface language saved");
  }
  assert.equal((await read()).response_language, chosen, "interface language preserves reply choice");
  await reloadInto(client, workspace, "workspace after reload");
  assert(await evaluateBoolean(client, "document.querySelector('#first-run-reply-language') === null"), "reply choice is not asked again");
  assert.equal((await read()).response_language, chosen, "reply choice survives reload");
}

async function reloadInto(client: CdpClient, state: string, label: string): Promise<void> {
  const origin = await evaluateString(client, "String(performance.timeOrigin)");
  await client.send("Page.reload");
  await waitForExpression(client, `String(performance.timeOrigin) !== ${JSON.stringify(origin)} && (${state})`, label);
}
