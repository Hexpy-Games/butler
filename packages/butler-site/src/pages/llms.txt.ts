// llms.txt (llmstxt.org): what Butler is and where each topic is explained, as one plain file for answer engines.
// The lines come from the same feature list the pages use, so the file and the pages say the same thing.
import type { APIRoute } from "astro";
import { featureHref, features, homeHref } from "../home/features/features";
import type { Lang } from "../home/lang";
import { REPOSITORY_URL } from "../site/meta";
import { docsRoot, privacyHref } from "../site/nav";

export const GET: APIRoute = ({ site }) => {
  const base = import.meta.env.BASE_URL;
  const origin = site ?? new URL("https://butler.hexpy.games");
  const abs = (path: string) => new URL(path, origin).href;
  const list = (lang: Lang) => features(lang).map((item) => `- [${item.page}](${abs(featureHref(base, item.slug, lang))}): ${item.description}`);
  const text = [
    "# Butler (버틀러)",
    "",
    "> Butler is a free, open-source AI assistant that works on your own computer. You hand it tasks in chat or on a schedule, connect a local model or a cloud provider such as ChatGPT, and your chats, memory, files and passwords stay on your machine. It runs on macOS, Windows and Linux and is made by HexpyGames under the MIT license.",
    "",
    `The site is in Korean (${abs(homeHref(base, "ko"))}) and English (${abs(homeHref(base, "en"))}). Each feature has a page of its own.`,
    "",
    "## Features",
    "",
    ...list("en"),
    "",
    "## 기능 (한국어)",
    "",
    ...list("ko"),
    "",
    "## Manual and downloads",
    "",
    `- [User guide](${abs(docsRoot(base, "en"))}): how to install, connect models and use each feature`,
    `- [사용 설명서](${abs(docsRoot(base, "ko"))}): 설치, 모델 연결, 기능별 사용법`,
    `- [Downloads](${REPOSITORY_URL}/releases/latest): installers for macOS, Windows and Linux`,
    `- [Source code](${REPOSITORY_URL}): the whole product, MIT license`,
    "",
    "## Optional",
    "",
    `- [Privacy policy](${abs(privacyHref(base, "en"))})`,
    `- [개인정보 처리방침](${abs(privacyHref(base, "ko"))})`,
    "",
  ].join("\n");
  return new Response(text, { headers: { "content-type": "text/plain; charset=utf-8" } });
};
