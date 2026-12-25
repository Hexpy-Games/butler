import { fromMarkdown } from "mdast-util-from-markdown";
import { createContext, useContext, type JSX, type ReactNode } from "react";
import { $createNodeSelection, $setSelection, $getRoot, DecoratorNode, type NodeKey, type SerializedLexicalNode, type Spread } from "lexical";
import { CodeNode, type SerializedCodeNode } from "@lexical/code-core";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { useLexicalNodeSelection } from "@lexical/react/useLexicalNodeSelection";
import { ArtifactPreviewImage, BlockActionFrame, DocumentBlockEmbed, MediaFrame, Typo } from "@/butler-ds";
import { AnswerBlocks } from "../conversation/AnswerBlocks";
import type { AnswerBlocksView } from "../../../../../../butler-protocol/src/answer-blocks-view";
import { toMarkdown } from "../../../../../../butler-protocol/src/answer-blocks-markdown";
import { appCopy } from "@/app/copy";
import { api } from "@/app/api";
import { gatewayImageSource } from "@/app/messageFileUrls";
import { notifyStatus } from "@/app/notifications";
import { libraryChanged } from "@/app/libraryEvents";
import type { MessageFileRef } from "@/app/types";
import { useMessageFileSource } from "@/hooks/useMessageFileSource";
import type { DocumentAsset } from "./documentApi";
import { DocumentMarkdown } from "./DocumentReadView";
export const DocumentOperations = createContext<{ id: string; flush: () => Promise<void> }>({ id: "", flush: async () => undefined });
export const DocumentAssets = createContext<DocumentAsset[]>([]);
/** The files an `attachment:` image in the text may show. */
export const EditorFiles = createContext<{ files: MessageFileRef[]; refresh: () => Promise<unknown> }>({ files: [], refresh: async () => undefined });
/** How a host draws verbatim units in place of the document reader: a task never loads remote images. */
export const RawMarkdownView = createContext<((raw: string) => ReactNode) | null>(null);
type UnitJSON = SerializedLexicalNode & { raw: string };
function decorateImages(spec: AnswerBlocksView, assets: DocumentAsset[]): AnswerBlocksView {
  return JSON.parse(JSON.stringify(spec), (_key, value) => {
    if (value && typeof value === "object" && typeof value.img === "string") {
      const asset = assets.find(asset => asset.id === value.img);
      if (asset) return { ...value, image_url: asset.signed_url ?? asset.url, image_width: asset.image_width, image_height: asset.image_height };
    }
    return value;
  });
}
function Unit({ nodeKey, raw, type }: { nodeKey: NodeKey; raw: string; type: string }) {
  const [selected] = useLexicalNodeSelection(nodeKey);
  const [editor] = useLexicalComposerContext();
  const assets = useContext(DocumentAssets);
  const operations = useContext(DocumentOperations);
  const view = useContext(RawMarkdownView);
  let content: ReactNode;
  if (type === "document-blocks") {
    const node = fromMarkdown(raw).children[0];
    const spec = JSON.parse(node?.type === "code" ? node.value : "{}") as AnswerBlocksView;
    const copy = appCopy.conversation.answerBlocks;
    const save = async () => {
      await operations.flush();
      const index = editor.getEditorState().read(() => $getRoot().getChildren().filter(node => node instanceof RawMarkdownNode && fromMarkdown(node.getTextContent()).children.some(part => part.type === "code" && part.lang === "blocks")).findIndex(node => node.getKey() === nodeKey));
      await api(`/documents/${encodeURIComponent(operations.id)}/blocks/${index}`, { method: "POST" });
      libraryChanged(); notifyStatus(copy.savedToLibrary);
    };
    content = <BlockActionFrame actionsLabel={appCopy.browser.more} actions={[
      { label: copy.copy, onSelect: () => { void navigator.clipboard.writeText(toMarkdown(decorateImages(spec, assets), gatewayImageSource)); } },
      { label: copy.saveToLibrary, onSelect: () => { void save().catch(() => notifyStatus(appCopy.library.failed, { tone: "error" })); } },
    ]}><AnswerBlocks sets={[{ call_id: nodeKey, set_ids: [], spec: decorateImages(spec, assets) }]} preview /></BlockActionFrame>;
  } else if (type === "document-image") {
    const paragraph = fromMarkdown(raw).children[0];
    const image = paragraph?.type === "paragraph" ? paragraph.children[0] : undefined;
    const asset = assets.find(asset => image?.type === "image" && asset.id === image.url);
    content = <MediaFrame src={gatewayImageSource(asset?.signed_url ?? asset?.url)} natural={asset?.image_width && asset?.image_height ? { width: asset.image_width, height: asset.image_height } : undefined} alt={image?.type === "image" ? image.alt ?? "" : ""} />;
  } else content = view ? view(raw) : <DocumentMarkdown raw={raw} assets={assets} />;
  return <div onMouseDown={event => { if (!(event.target as Element).closest("button,a,input")) event.preventDefault(); }}
    onClick={event => { if ((event.target as Element).closest("button,a,input")) return; event.stopPropagation(); editor.getRootElement()?.focus({ preventScroll: true });
      editor.update(() => { const selection = $createNodeSelection(); selection.add(nodeKey); $setSelection(selection); }); }}>
    <DocumentBlockEmbed selected={selected}>{content}</DocumentBlockEmbed>
  </div>;
}
/** Canonical Markdown units retain unknown syntax and frozen specs verbatim. */
export class RawMarkdownNode extends DecoratorNode<JSX.Element> {
  __raw: string;
  static getType() { return "document-raw"; }
  static clone(node: RawMarkdownNode) { return new RawMarkdownNode(node.__raw, node.__key); }
  constructor(raw = "", key?: NodeKey) { super(key); this.__raw = raw; }
  createDOM() { const element = document.createElement("div"); element.contentEditable = "false"; return element; }
  updateDOM() { return false; }
  isInline() { return false; }
  getTextContent() { return this.__raw; }
  exportJSON(): UnitJSON { return { ...super.exportJSON(), type: this.getType(), version: 1, raw: this.__raw }; }
  static importJSON(value: UnitJSON) { return new RawMarkdownNode(value.raw); }
  decorate() { return <Unit nodeKey={this.__key} raw={this.__raw} type={this.getType()} />; }
}
export class BlocksNode extends RawMarkdownNode {
  static getType() { return "document-blocks"; }
  static clone(node: BlocksNode) { return new BlocksNode(node.__raw, node.__key); }
  static importJSON(value: UnitJSON) { return new BlocksNode(value.raw); }
}
export class ImageNode extends RawMarkdownNode {
  static getType() { return "document-image"; }
  static clone(node: ImageNode) { return new ImageNode(node.__raw, node.__key); }
  static importJSON(value: UnitJSON) { return new ImageNode(value.raw); }
}
/** A fenced block, drawn as a `<pre>` so it takes MarkdownContent's block style. */
export class CodeBlockNode extends CodeNode {
  static getType() { return "document-code"; }
  static clone(node: CodeBlockNode) { return new CodeBlockNode(node.__language ?? undefined, node.__key); }
  static importJSON(value: SerializedCodeNode) { return new CodeBlockNode().updateFromJSON(value); }
  createDOM() { const element = document.createElement("pre"); element.setAttribute("spellcheck", "false"); return element; }
  updateDOM() { return false; }
}
type InlineImageJSON = Spread<{ url: string; alt: string; title: string | null }, SerializedLexicalNode>;
function InlineImage({ url, alt }: { url: string; alt: string }) {
  const { files, refresh } = useContext(EditorFiles);
  const id = /^attachment:/iu.test(url) ? url.slice("attachment:".length) : undefined;
  const file = files.find(file => file.file_id === id && file.kind === "image");
  const source = useMessageFileSource(file, refresh);
  if (!file) return <Typo.Caption>{alt || url}</Typo.Caption>;
  return source.src ? <ArtifactPreviewImage src={source.src} alt={alt} onError={source.onError} onLoad={source.onLoad} /> : null;
}
/** An image inside a line of text; its text is its Markdown. */
export class InlineImageNode extends DecoratorNode<JSX.Element> {
  __url: string;
  __alt: string;
  __title: string | null;
  static getType() { return "inline-image"; }
  static clone(node: InlineImageNode) { return new InlineImageNode(node.__url, node.__alt, node.__title, node.__key); }
  constructor(url = "", alt = "", title: string | null = null, key?: NodeKey) { super(key); this.__url = url; this.__alt = alt; this.__title = title; }
  createDOM() { return document.createElement("span"); }
  updateDOM() { return false; }
  isInline() { return true; }
  getTextContent() { return `![${this.__alt}](${this.__url})`; }
  exportJSON(): InlineImageJSON { return { ...super.exportJSON(), type: this.getType(), version: 1, url: this.__url, alt: this.__alt, title: this.__title }; }
  static importJSON(value: InlineImageJSON) { return new InlineImageNode(value.url, value.alt, value.title); }
  decorate() { return <InlineImage url={this.__url} alt={this.__alt} />; }
}
