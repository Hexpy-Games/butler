import { useContext, useMemo } from "react";
import { PixelRatio, View, useWindowDimensions } from "react-native";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { link, toMarkdown } from "../../../butler-protocol/src/answer-blocks-markdown.ts";
import { parseAnswerBlocks } from "../../../butler-protocol/src/answer-blocks-parse.ts";
import type { AnswerBlockView } from "../../../butler-protocol/src/answer-blocks-view.ts";
import type { AnswerBlockSet, AnswerMedia } from "../../../butler-protocol/src/app-contracts.ts";
import { Markdown, Text, useTokens } from "@/ds";
import { TILE_RADIUS } from "@/ds/AttachmentTiles";
import { ImageFrame } from "@/ds/ImageFrame";
import { AnimatedPressable, usePress } from "@/ds/internal/press";
import { useAppLocale } from "@/i18n";
import { saveImage, shareImage } from "./imageActions";
import { assetImage, frameFit, imageAspect } from "./imageOutputs";
import { ImageSessionContext, openImageViewer } from "./imageViewer";
import { useConversation } from "./live";
import { AnswerReport } from "./AnswerReport";

export function AnswerBlocks({ sets }: { sets: AnswerBlockSet[] }) {
  const t = useTokens();
  const blocks = useMemo(() => sets.flatMap(set => parseAnswerBlocks(set.spec)?.blocks ?? []), [sets]);
  return <View style={{ width: "100%", gap: t.length("--space-3") }}>
    {blocks.map((block, index) => <Block key={index} block={block} />)}
  </View>;
}

function Block({ block }: { block: AnswerBlockView }) {
  const t = useTokens();
  const stack = { gap: t.length("--space-3") };
  const title = "title" in block && block.title ? <Text weight="semibold">{block.title}</Text> : null;
  switch (block.type) {
    case "columns": case "group":
      return <View style={stack}>
        {title}
        {block.blocks.map((child, index) => <Block key={index} block={child} />)}
      </View>;
    case "tabs":
      return <View style={stack}>
        {title}
        {block.tabs.map((tab, index) => <View key={index} style={stack}>
          <Text weight="semibold">{tab.label}</Text>
          {tab.blocks.map((child, childIndex) => <Block key={childIndex} block={child} />)}
        </View>)}
      </View>;
    case "image":
      return <View style={stack}>{title}<AnswerImage block={block} /></View>;
    case "gallery":
      return <View style={stack}>
        {title}
        {block.items.map((item, index) => <AnswerImage key={index} block={item} media={block.media} />)}
      </View>;
    case "cards":
      return <View style={stack}>
        {title}
        {block.items.map((item, index) => <View key={index} style={stack}>
          {item.img ? <AnswerPicture item={{ ...item, img: item.img }} media={block.media} label={item.title} /> : null}
          <Markdown text={toMarkdown({ v: 2, blocks: [{ ...block, title: undefined, items: [{ ...item, img: undefined }] }] })} />
        </View>)}
      </View>;
    case "text": case "table": case "facts": case "metrics": case "chart": case "callout":
    case "actions": case "timeline": case "checklist": case "progress": case "quote":
      return <Markdown text={toMarkdown({ v: 2, blocks: [block] })} />;
    case "report": return <AnswerReport report={block} />;
    case "epics":
      return null;
  }
}

function sourceSite(source: string): string {
  try { return new URL(source).hostname.replace(/^www\./, ""); } catch { return source; }
}

type PictureItem = { img: string; image_url?: string; image_width?: number; image_height?: number };

function AnswerImage({ block, media }: { block: PictureItem & { caption?: string; source?: string }; media?: AnswerMedia }) {
  const copy = getAppCopy(useAppLocale());
  const t = useTokens();
  const { caption, source } = block;
  return <View style={{ gap: t.length("--space-1") }}>
    <AnswerPicture item={block} media={media} label={caption ?? copy.conversation.answerBlocks.image} />
    {caption ? <Text variant="caption" tone="secondary">{caption}</Text> : null}
    {source ? <Markdown text={link(sourceSite(source), source)} /> : null}
  </View>;
}

function AnswerPicture({ item, media, label }: { item: PictureItem; media?: AnswerMedia; label: string }) {
  const { access, client } = useConversation();
  const session = useContext(ImageSessionContext);
  const copy = getAppCopy(useAppLocale());
  const t = useTokens();
  const press = usePress({ scale: true });
  const windowWidth = useWindowDimensions().width;
  const { image_url, image_width: w, image_height: h } = item;
  const aspect = media ?? imageAspect(w ?? 0, h ?? 0);
  const fit = media ? "fill" : frameFit(w ?? 0, h ?? 0);
  const [aspectWidth, aspectHeight] = aspect.split(":").map(Number);
  const source = image_url && access ? assetImage({ image_url }, access, windowWidth * PixelRatio.get()) : undefined;
  return <AnimatedPressable accessibilityRole="button" accessibilityLabel={copy.conversation.imageViewer.viewImage(label)}
    {...press.handlers} onPress={() => openImageViewer([{
      source: image_url && access ? assetImage({ image_url }, access) : { uri: "", headers: {} },
      alt: label, width: w ?? aspectWidth, height: h ?? aspectHeight,
      share: image_url && access ? shareImage(access, image_url, `${item.img}.png`, label, copy) : undefined,
      save: image_url && access && client ? saveImage(client, item.img, session, label, copy) : undefined,
    }], 0)} style={[press.scaleStyle, { opacity: press.opacity, borderRadius: TILE_RADIUS,
      boxShadow: press.focused ? t.shadow("--focus-ring") : undefined }]}>
    <ImageFrame source={source} aspect={aspect} fit={fit} />
  </AnimatedPressable>;
}
