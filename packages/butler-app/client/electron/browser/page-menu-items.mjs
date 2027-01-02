import { popupPlatform } from "../butler-platform/popup-window.mjs";
import { loopbackUrl, webUrl } from "./policy.mjs";

export function pageMenuItems({ tab, url }, params, copy, browserName) {
  const items = [];
  const separator = { separator: true };
  const mac = popupPlatform() === "darwin";
  const shortcut = (key, shift = false) => mac ? `${shift ? "⇧" : ""}⌘${key}` : `Ctrl+${shift ? "Shift+" : ""}${key}`;
  const item = (id, label, enabled = true, key, needsChat = false) => ({ id, label, enabled,
    ...(key ? { shortcut: key } : {}), ...(needsChat ? { needsChat } : {}) });
  const link = webUrl(params.linkURL);
  const selection = params.selectionText?.trim();
  if (link) {
    items.push(item("open-link", copy.openInNewTab), item("external-link", copy.openInBrowser(browserName)), separator,
      item("copy-link", copy.copyLink), item("download-link", copy.downloadLink));
  }
  const address = Boolean(webUrl(params.srcURL));
  if (params.mediaType === "image") {
    if (items.length) items.push(separator);
    items.push(item("open-source", copy.openImage, address), item("save-source", copy.saveImage, address || /^data:image\//iu.test(params.srcURL)),
      item("copy-image", copy.copyImage), item("copy-source", copy.copyImageAddress, address), separator,
      item("attach-image", copy.attachImage, true, undefined, true));
  } else if (address && ["video", "audio"].includes(params.mediaType)) {
    if (items.length) items.push(separator);
    const video = params.mediaType === "video";
    items.push(item("open-source", video ? copy.openVideo : copy.openAudio), item("save-source", video ? copy.saveVideo : copy.saveAudio),
      item("copy-source", video ? copy.copyVideoAddress : copy.copyAudioAddress));
  }
  if (params.isEditable) {
    if (items.length) items.push(separator);
    const edit = params.editFlags;
    items.push(item("undo", copy.undo, edit.canUndo, shortcut("Z")), item("redo", copy.redo, edit.canRedo, shortcut("Z", true)), separator,
      item("cut", copy.cut, edit.canCut, shortcut("X")), item("copy", copy.copy, edit.canCopy, shortcut("C")),
      item("paste", copy.paste, edit.canPaste, shortcut("V")), item("pasteAndMatchStyle", copy.pasteAndMatchStyle, edit.canPaste), separator,
      item("selectAll", copy.selectAll, edit.canSelectAll, shortcut("A")));
  } else if (selection && !(link && selection === params.linkText?.trim())) {
    if (items.length) items.push(separator);
    const characters = Array.from(selection.replace(/\s+/gu, " "));
    const text = characters.slice(0, 24).join("") + (characters.length > 24 ? "…" : "");
    items.push(item("copy", copy.copy, true, shortcut("C")), item("search", copy.search(text)), separator,
      item("quote", copy.quoteInChat, url?.length <= 8192 && Boolean(webUrl(url)), undefined, true));
  }
  if (!items.length) {
    items.push(item("back", copy.back, tab.canBack, shortcut("[")), item("forward", copy.forward, tab.canForward, shortcut("]")),
      item("reload", copy.reload, Boolean(tab.url), shortcut("R")), separator, item("attach-view", copy.attachView, true, undefined, true),
      separator, item("print", copy.print, !tab.dialog, shortcut("P")), item("external-page", copy.openInBrowser(browserName), Boolean(webUrl(tab.url))));
  }
  if (loopbackUrl(tab.url)) items.push(separator, item("inspect", copy.inspect));
  return items;
}
