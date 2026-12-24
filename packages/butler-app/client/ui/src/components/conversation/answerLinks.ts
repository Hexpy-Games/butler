import { defaultUrlTransform } from "react-markdown";
import type { MessageRecord, SessionArtifactSummary } from "@/app/types.ts";
import { isExternalHref } from "@/butler-ds";
import { fileArtifact } from "./workingFiles";

interface AnswerLinkGroups extends Pick<MessageRecord, "attachments" | "artifacts"> {
  messages: MessageRecord[];
  sessionArtifacts?: SessionArtifactSummary[];
}

type AnswerLinkTarget =
  | "external"
  | { kind: "document"; id: string }
  | { kind: "file"; artifact: SessionArtifactSummary };

export function answerUrlTransform(value: string): string {
  if (/^file:/i.test(value) || /^[A-Za-z]:[\\/]/.test(value)) return value;
  return defaultUrlTransform(value);
}

export function answerLinkTarget(href: string | undefined, groups: AnswerLinkGroups): AnswerLinkTarget | undefined {
  if (!href) return;
  const [linkPath] = href.split(/[?#]/, 1);
  if (href.startsWith("#") || /^mailto:/i.test(href) || isExternalHref(href)) return "external";

  let path: string;
  try {
    path = decodeURIComponent(linkPath)
      .replace(/\\/g, "/")
      .replace(/^file:\/\/(?:\/(?=[A-Za-z]:\/))?/i, "")
      .replace(/^\.\//, "");
  } catch {
    return;
  }
  const document = /^\/documents\/([^/]+)$/.exec(path);
  if (document) return { kind: "document", id: document[1] };

  const matches = ({ url, source_label }: Pick<SessionArtifactSummary, "url" | "source_label">) =>
    path === url || Boolean(source_label && (path === source_label || path.endsWith(`/${source_label}`)));
  const fileGroups: Array<Pick<MessageRecord, "attachments" | "artifacts">> = [
    groups, ...groups.messages.slice().reverse(), { artifacts: groups.sessionArtifacts },
  ];
  for (const group of fileGroups) {
    const attachment = group.attachments?.find(matches);
    const artifact = group.artifacts?.find((item) => attachment ? item.file_id === attachment.file_id : matches(item));
    if (artifact) return { kind: "file", artifact };
    if (attachment) return { kind: "file", artifact: fileArtifact(attachment) };
  }
}
