/** What the window paints during the landing, as composited frames: the page itself cannot see a see-through moment. */
import { strict as assert } from "node:assert";
import type { Page } from "playwright";
import { waitBrowser } from "./browser-agent-app";

type Span = { on: number; off: number };

/**
 * Records every frame from now on. The returned check stops the recording and fails when a frame is much darker than
 * both the screen the recording starts on and the one it ends on.
 */
export async function recordLanding(page: Page) {
  const session = await page.context().newCDPSession(page);
  const frames: { at: number; data: string }[] = [];
  session.on("Page.screencastFrame", (event) => {
    frames.push({ at: (event.metadata.timestamp ?? 0) * 1000, data: event.data });
    void session.send("Page.screencastFrameAck", { sessionId: event.sessionId }).catch(() => {});
  });
  await page.evaluate(() => {
    const span = (window as unknown as { landingSpan: Span }).landingSpan = { on: 0, off: 0 };
    new MutationObserver(() => {
      if (document.documentElement.hasAttribute("data-setup-landing")) span.on ||= Date.now();
      else if (span.on) span.off ||= Date.now();
    }).observe(document.documentElement, { attributeFilter: ["data-setup-landing"] });
  });
  await session.send("Page.startScreencast", { format: "jpeg", quality: 80, maxWidth: 320, everyNthFrame: 1 });
  await waitBrowser(async () => frames.length > 0, "the first frame is recorded");
  return async () => {
    await session.send("Page.stopScreencast");
    await session.detach();
    const span = await page.evaluate(() => (window as unknown as { landingSpan: Span }).landingSpan);
    const moving = frames.filter((frame) => frame.at >= span.on && frame.at <= span.off).length;
    assert(moving >= 5, `frames of the movement: ${moving} of ${frames.length}`);
    const luma = await meanLuma(page, frames.map((frame) => frame.data));
    const first = luma[0]!, last = luma.at(-1)!, lowest = Math.min(...luma);
    assert(lowest >= 0.75 * Math.min(first, last), `no frame goes dark: ${JSON.stringify({ first, last, lowest,
      at: Math.round(frames[luma.indexOf(lowest)]!.at - span.on) })}`);
  };
}

/** The mean brightness (0-255) of each JPEG, decoded by the page. */
function meanLuma(page: Page, jpegs: string[]) {
  return page.evaluate(async (datas) => {
    const means: number[] = [];
    for (const data of datas) {
      const image = await createImageBitmap(new Blob([Uint8Array.from(atob(data), (char) => char.charCodeAt(0))], { type: "image/jpeg" }));
      const context = new OffscreenCanvas(image.width, image.height).getContext("2d")!;
      context.drawImage(image, 0, 0);
      const pixels = context.getImageData(0, 0, image.width, image.height).data;
      let sum = 0;
      for (let at = 0; at < pixels.length; at += 4) sum += 0.2126 * pixels[at]! + 0.7152 * pixels[at + 1]! + 0.0722 * pixels[at + 2]!;
      means.push(Math.round(sum / (pixels.length / 4)));
    }
    return means;
  }, jpegs);
}
