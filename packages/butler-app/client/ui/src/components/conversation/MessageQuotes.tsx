import { appCopy, useAppLocale } from "@/app/copy";
import type { MessageQuote } from "@/app/messageContent";
import { openMessage } from "@/app/messageNavigation";
import { QuotedPassage, QuotedPassageList } from "@/butler-ds";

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
    {quotes.map((quote, index) => <QuotedPassage key={index} text={quote.text} code={quote.code}
      lines={lines} openLabel={copy.openSource} onOpen={() => void openMessage(sessionId, quote.source.message_id)}
      removeLabel={copy.remove} onRemove={onRemove ? () => onRemove(index) : undefined} />)}
  </QuotedPassageList>;
}
