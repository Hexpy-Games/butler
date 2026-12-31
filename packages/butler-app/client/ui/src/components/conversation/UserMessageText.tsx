import { useAppLocale } from "@/app/copy.ts";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { Button, FileText, InlineReference, Typo } from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import type { MessageRecord } from "@/app/types";
import { MessageQuotes } from "./MessageQuotes";
import { useQuoteSource } from "./quotes";
import { SessionReferenceText } from "./SessionReferenceText";
import { ProjectReferenceText } from "./editor/ProjectReferenceNode";

const COLLAPSED_LINES = 5 as const;

export function UserMessageText({ message }: { message: MessageRecord }) {
  const { text, content_parts: contentParts, chat_id: sessionId } = message;
  const quoteSource = useQuoteSource(message);
  useAppLocale();
  const [expanded, setExpanded] = useState(false);
  const [overflowing, setOverflowing] = useState(false);
  const textRef = useRef<HTMLElement>(null);
  const id = useId();

  useLayoutEffect(() => {
    const element = textRef.current;
    if (!element) return;
    const measure = () => {
      const lineHeight = Number.parseFloat(window.getComputedStyle(element).lineHeight);
      setOverflowing(element.scrollHeight > lineHeight * COLLAPSED_LINES + 1);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [text]);

  return (
    <>
      {sessionId && <MessageQuotes quotes={contentParts?.quotes} sessionId={sessionId} lines={3} />}
      <Typo.Text
        as="div"
        id={id}
        ref={textRef}
        wrap="pre"
        lineClamp={expanded ? undefined : COLLAPSED_LINES}
        data-test-class="user-message-text"
        data-quote-source={quoteSource}
      >
        {contentParts ? contentParts.parts.map((part, index) => part.type === "text" ? part.text : part.type === "session_ref" ?
          <SessionReferenceText key={index} sessionId={part.sessionId} title={part.titleSnapshot} /> : part.type === "project_ref" ?
          <ProjectReferenceText key={index} projectId={part.projectId} titleSnapshot={part.titleSnapshot} interactive /> :
          <InlineReference key={index} icon={<FileText />}>{part.titleSnapshot}</InlineReference>) : text}
      </Typo.Text>
      {overflowing && (
        <Button
          type="button"
          variant="inline"
          aria-controls={id}
          aria-expanded={expanded}
          onClick={() => setExpanded((value) => !value)}
        >
          {expanded ? appCopy.conversation.messageActions.showLess : appCopy.conversation.messageActions.showMore}
        </Button>
      )}
    </>
  );
}
