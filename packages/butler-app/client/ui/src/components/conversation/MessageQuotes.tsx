import { appCopy, useAppLocale } from "@/app/copy";
import type { MessageQuote } from "@/app/messageContent";
import { openMessage } from "@/app/messageNavigation";
import { Box, Button, Clickable, Inline, QuotedPassage, QuotedPassageList, Stack, Tooltip, Typo, X } from "@/butler-ds";
import { openLink } from "../browser/browserBridge";

function openQuote(quote: MessageQuote, sessionId: string) {
  const { source } = quote;
  void (source.kind === "page" ? openLink(source.url) : openMessage(sessionId, source.message_id));
}

function openQuoteLabel(quote: MessageQuote) {
  const copy = appCopy.conversation.quotes;
  return quote.source.kind === "page" ? copy.openPage : copy.openSource;
}

export function MessageQuotes({ quotes, sessionId, lines = 2 }: {
  quotes?: MessageQuote[];
  sessionId: string;
  lines?: 2 | 3;
}) {
  useAppLocale();
  if (!quotes?.length) return null;
  return <QuotedPassageList>
    {quotes.map((quote, index) => <QuotedPassage key={index} text={quote.text} code={quote.code}
      lines={lines} openLabel={openQuoteLabel(quote)} onOpen={() => openQuote(quote, sessionId)} />)}
  </QuotedPassageList>;
}

export function ComposerQuotes({ quotes, sessionId, onRemove }: {
  quotes: MessageQuote[];
  sessionId: string;
  onRemove: (index: number) => void;
}) {
  useAppLocale();
  if (!quotes.length) return null;
  const copy = appCopy.conversation.quotes;
  return <Box padding="md">
    <Stack gap="sm">
      {quotes.map((quote, index) => {
        const Text = quote.code ? Typo.Code : Typo.Text;
        return <Box key={index} surface="muted" border="hairline" radius="popover" padding="sm" paddingStart="md" data-slot="quoted-passage">
          <Inline wrap={false} cross="start" gap="sm">
            <Box grow minWidth="0" alignSelf="center">
              <Clickable variant="text" stretch aria-description={openQuoteLabel(quote)} onClick={() => openQuote(quote, sessionId)}>
                <Text as="span" wrap="pre" lineClamp={2}>{quote.text}</Text>
              </Clickable>
            </Box>
            <Tooltip label={copy.remove}>
              <Button type="button" size="icon-xs" variant="borderless" aria-label={copy.remove} onClick={() => onRemove(index)}>
                <X size="sm" />
              </Button>
            </Tooltip>
          </Inline>
        </Box>;
      })}
    </Stack>
  </Box>;
}
