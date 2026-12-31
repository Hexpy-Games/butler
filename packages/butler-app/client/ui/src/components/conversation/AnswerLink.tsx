import type { ComponentProps, MouseEvent } from "react";
import { useMessageNavigation } from "@/app/messageNavigation";
import { useButlerStore } from "@/app/store.ts";
import type { MessageFileRef, SessionArtifactSummary } from "@/app/types.ts";
import { MarkdownLink } from "@/butler-ds";
import { openDocument } from "../documents/documentApi";
import { answerLinkTarget } from "./answerLinks";

type AnswerLinkProps = ComponentProps<typeof MarkdownLink> & {
  attachments?: MessageFileRef[];
  artifacts?: SessionArtifactSummary[];
};

export function AnswerLink({ attachments, artifacts, node, href, children, ...props }: AnswerLinkProps) {
  const messages = useButlerStore((state) => state.messages);
  const sessionView = useButlerStore((state) => state.sessionView);
  const activeChatId = useButlerStore((state) => state.activeChatId);
  const pageMessages = useMessageNavigation(({ page }) => page?.sessionId === activeChatId ? page.messages : undefined);
  const target = answerLinkTarget(href, { attachments, artifacts, messages: pageMessages ?? messages, sessionArtifacts: sessionView?.artifacts });

  if (target === "external") return <MarkdownLink {...props} node={node} href={href}>{children}</MarkdownLink>;
  if (!target) return <span>{children}</span>;

  const openTarget = (event: MouseEvent<HTMLAnchorElement>) => {
    event.preventDefault();
    if (target.kind === "file") useButlerStore.getState().openArtifact(target.artifact);
    else openDocument({ id: target.id, title: event.currentTarget.textContent ?? "", chat_id: activeChatId });
  };

  return <a {...props} href={href} onClick={openTarget}>{children}</a>;
}
