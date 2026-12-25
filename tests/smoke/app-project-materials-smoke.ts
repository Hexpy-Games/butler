import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import type { Locator } from "playwright";
import { getAppCopy } from "../../packages/butler-i18n/src/index.ts";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { materialsToolCalls, seedProjectMaterials, type ProjectMaterialsContent } from "../support/project-materials-fixture.ts";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";

const content: ProjectMaterialsContent = {
  project: "여행 준비",
  chats: ["일정 정리"],
  files: [
    { chat: "일정 정리", prompt: "일정표를 만들어 줘", path: "plan.md", text: "첫 일정", title: "여행 일정표" },
    { chat: "일정 정리", prompt: "일정표를 고쳐 줘", path: "plan.md", text: "고친 일정", title: "여행 일정표" },
    { chat: "일정 정리", prompt: "예산표를 만들어 줘", path: "budget.csv", text: "item,cost\nbus,1", title: "여행 예산표" },
  ],
  documents: [{ chat: "일정 정리", title: "준비물 목록", body: "- 여권" }],
  pages: [{ chat: "일정 정리", prompt: "안내 페이지를 올려 줘", path: "guide.html", text: "<h1>안내</h1>", title: "여행 안내" }],
  attachments: [
    { chat: "일정 정리", name: "booking.txt", mime: "text/plain", bytes: "booking", prompt: "예약 내용을 읽어 줘" },
    { chat: "일정 정리", name: "memo.txt", mime: "text/plain", bytes: "memo", prompt: "메모를 읽어 줘" },
  ],
};
const artifacts = ["여행 일정표", "여행 예산표", "준비물 목록", "여행 안내"];
const attachments = content.attachments.map((attachment) => attachment.name);
const copy = getAppCopy("ko-KR");

const server = await createNativeAppServer({
  uiRoot: resolve("packages/butler-app/client/ui/dist"),
  stubToolCall: materialsToolCalls(content),
});
let browser: Awaited<ReturnType<typeof launchSmokeBrowser>> | undefined;
let failure: unknown;
const cleanupErrors: unknown[] = [];
try {
  await seedProjectMaterials(server, content);
  await server.api("/settings", { method: "PATCH", body: JSON.stringify({ language: "ko", appearance_theme: "light" }) });
  browser = await launchSmokeBrowser();
  const page = await browser.newPage({ viewport: { width: 1440, height: 1000 }, reducedMotion: "reduce" });
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await server.signIn(page);
  await page.goto(server.url, { waitUntil: "load" });
  await page.getByRole("button", { name: `${content.project} ${copy.sidebar.projectDashboard}`, exact: true }).click();
  const tab = page.getByRole("tab", { name: copy.projectSignpost.materials, exact: true });
  await tab.click();

  const section = (title: string) => page.locator("section", { has: page.getByRole("heading", { name: title, exact: true }) }).last();
  const labels = (scope: Locator) => scope.locator('[data-slot="nav-row-label"]');
  const row = (scope: Locator, title: string) => scope.getByRole("button")
    .filter({ has: page.locator('[data-slot="nav-row-label"]').getByText(title, { exact: true }) });
  const results = section(copy.library.kinds.artifact);
  const attached = section(copy.sessionInfo.attachments);
  const pinned = section(copy.projectSignpost.pinned);

  // 1. One row per item; the file delivered twice shows once.
  for (const title of artifacts) await row(results, title).waitFor();
  for (const name of attachments) await row(attached, name).waitFor();
  assert.equal(await labels(results).count(), artifacts.length);
  assert.equal(await labels(attached).count(), attachments.length);
  assert.equal(await pinned.count(), 0);

  // 2. Pin, unpin, pin again.
  const first = artifacts[0]!;
  const press = (scope: Locator, name: string) => row(scope, first).getByRole("button", { name, exact: true }).click();
  await press(results, copy.projectSignpost.pin);
  await row(pinned, first).waitFor();
  await row(results, first).waitFor({ state: "detached" });
  await press(pinned, copy.projectSignpost.unpin);
  await row(results, first).waitFor();
  await pinned.waitFor({ state: "detached" });
  await press(results, copy.projectSignpost.pin);
  await row(pinned, first).waitFor();
  await row(results, first).waitFor({ state: "detached" });

  // 3. A document and an attachment each become a composer attachment.
  const chip = (name: string) => page.getByRole("button", { name: copy.composer.removeFile(name), exact: true });
  await row(results, content.documents[0]!.title).getByRole("button", { name: copy.projectSignpost.addToComposer, exact: true }).click();
  await chip(`${content.documents[0]!.title}.md`).waitFor();
  await row(attached, attachments[0]!).getByRole("button", { name: copy.projectSignpost.addToComposer, exact: true }).click();
  await chip(attachments[0]!).waitFor();

  // 4. The reader names the chat and keeps source identifiers out.
  await labels(row(pinned, first)).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("heading", { name: first, exact: true }).waitFor();
  await dialog.getByText(content.chats[0]!, { exact: true }).waitFor();
  const metadata = copy.projectDocumentMetadata;
  for (const hidden of [metadata.sourceDetails, metadata.labels.id!, metadata.labels.source!]) {
    assert.equal(await dialog.getByText(hidden, { exact: true }).count(), 0, hidden);
  }
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "detached" });

  // 5. The overview shows four rows, the pin first.
  await page.getByRole("tab", { name: copy.projectSignpost.overview, exact: true }).click();
  const overview = section(copy.projectSignpost.materials);
  await labels(overview).first().waitFor();
  assert.equal(await labels(overview).count(), 4);
  assert.equal(await labels(overview).first().innerText(), first);
  await overview.getByRole("button", { name: copy.projectSignpost.loadMore, exact: true }).click();
  await row(pinned, first).waitFor();
  assert.equal(await tab.getAttribute("aria-selected"), "true");

  // 6.
  assert.deepEqual(errors, [], "No renderer errors");
} catch (error) { failure = error; }
finally {
  const closed = await Promise.allSettled([browser?.close(), server.stop()]);
  cleanupErrors.push(...closed.flatMap((result) => result.status === "rejected" ? [result.reason] : []));
}
if (failure || cleanupErrors.length) throw new AggregateError([...(failure ? [failure] : []), ...cleanupErrors], "Project materials smoke failed");
console.log(JSON.stringify({ result: "PASS" }));
