import { appCopy, useAppLocale } from "@/app/copy";
import type { MessageQuote } from "@/app/messageContent";
import { openMessage } from "@/app/messageNavigation";
import { QuotedPassage, QuotedPassageList } from "@/butler-ds";
import { openLink } from "../browser/browserBridge";

export function MessageQuotes({ quotes, sessionId, lines = 2, onRemove }: {
  quotes?: MessageQuote[];
  sessionId: string;
  lines?: 2 | 3;
  onRemove?: (index: number) => void;
}) {
  useAppLocale();
  if (!quotes?.length) return null;
  const copy = appCopy.conversation.quotes;
  return <QuotedPassageList>
    {quotes.map(({ source, text, code }, index) => <QuotedPassage key={index} text={text} code={code}
      lines={lines} openLabel={source.kind === "page" ? copy.openPage : copy.openSource}
      onOpen={() => void (source.kind === "page" ? openLink(source.url) : openMessage(sessionId, source.message_id))}
      removeLabel={copy.remove} onRemove={onRemove ? () => onRemove(index) : undefined} />)}
  </QuotedPassageList>;
}
