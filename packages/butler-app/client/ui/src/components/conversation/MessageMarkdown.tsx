import { useAppLocale } from "@/app/copy.ts";
import { memo, useMemo, type ComponentProps } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { appCopy } from "@/app/copy.ts";
import type { MessageFileRef, SessionArtifactSummary } from "@/app/types.ts";
import { MarkdownContent, rehypeTextLang, MarkdownTable, useStreamingReveal } from "@/butler-ds";
import type { RefreshFileUrls } from "@/hooks/useMessageFileSource.ts";
import { AnswerLink } from "./AnswerLink";
import { useReplyFavicon } from "./answerBlockActions";
import { answerUrlTransform } from "./answerLinks";
import { MarkdownCodeBlock } from "./MarkdownCodeBlock";
import { MessageInlineImage } from "./MessageInlineImage";
import { remarkPunctuationBoldSuffix } from "./remarkPunctuationBoldSuffix";
import { MATH_COMPONENTS } from "../markdown/MathFormula";
import { remarkMath } from "../markdown/remarkMath";

const EMPTY_ATTACHMENTS: MessageFileRef[] = [];
const EMPTY_ARTIFACTS: SessionArtifactSummary[] = [];
const MESSAGE_MARKDOWN_PLUGINS: ComponentProps<typeof ReactMarkdown>["remarkPlugins"] = [
  [remarkGfm, { singleTilde: false }],
  remarkPunctuationBoldSuffix,
  remarkMath,
];
const STREAMING_MARKDOWN_PLUGINS: typeof MESSAGE_MARKDOWN_PLUGINS = [[remarkGfm, { singleTilde: false }], remarkPunctuationBoldSuffix, [remarkMath, { streaming: true }]];

function markdownComponents(
  attachments: MessageFileRef[],
  artifacts: SessionArtifactSummary[],
  refreshFileUrls: RefreshFileUrls | undefined,
) {
  return {
    ...MATH_COMPONENTS,
    pre: MarkdownCodeBlock,
    table: MarkdownTable,
    a: (props: ComponentProps<typeof AnswerLink>) => (
      <AnswerLink {...props} attachments={attachments} artifacts={artifacts} />
    ),
    img: ({
      node: _node,
      ...props
    }: React.ImgHTMLAttributes<HTMLImageElement> & { node?: unknown }) => (
      <MessageInlineImage
        {...props}
        artifacts={artifacts}
        attachments={attachments}
        refreshFileUrls={refreshFileUrls}
      />
    ),
  };
}

interface MessageMarkdownProps {
  quoteSource?: string;
  attachments?: MessageFileRef[];
  /** Message artifacts, for inline `/message-files/<id>` images. */
  artifacts?: SessionArtifactSummary[];
  /** Refreshes signed file URLs once after an inline image fails to load. */
  refreshFileUrls?: RefreshFileUrls;
  text: string;
  /** Streaming text fades in chunk by chunk. */
  streaming?: boolean;
}

function MessageMarkdownComponent({
  quoteSource,
  attachments = EMPTY_ATTACHMENTS,
  artifacts = EMPTY_ARTIFACTS,
  refreshFileUrls,
  text,
  streaming = false,
}: MessageMarkdownProps) {
  useAppLocale();
  const faviconSrc = useReplyFavicon();
  const rehypePlugins = useStreamingReveal(text, streaming);
  const components = useMemo(
    () => markdownComponents(attachments, artifacts, refreshFileUrls),
    [attachments, artifacts, refreshFileUrls],
  );
  return (
    <section
      aria-label={appCopy.conversation.result.regionLabel}
      data-test-class="turn-result-section"
      data-quote-source={quoteSource}
    >
      <MarkdownContent data-test-class="markdown-document" faviconSrc={faviconSrc}>
        <ReactMarkdown
          components={components}
          rehypePlugins={[rehypeTextLang, ...rehypePlugins]}
          remarkPlugins={streaming ? STREAMING_MARKDOWN_PLUGINS : MESSAGE_MARKDOWN_PLUGINS}
          urlTransform={answerUrlTransform}
        >
          {text}
        </ReactMarkdown>
      </MarkdownContent>
    </section>
  );
}

export const MessageMarkdown = memo(MessageMarkdownComponent);
MessageMarkdown.displayName = "MessageMarkdown";
