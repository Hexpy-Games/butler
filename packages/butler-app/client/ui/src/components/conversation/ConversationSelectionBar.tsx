import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { appCopy, useAppLocale } from "@/app/copy";
import { Copy, DocumentFormatBar, Quote } from "@/butler-ds";
import { copySelection } from "./hooks/useMessageCopy";
import { quoteIntoComposer, selectedQuotes } from "./quotes";

export function ConversationSelectionBar() {
  useAppLocale();
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const selectionChanged = useRef(false);
  useEffect(() => {
    const hide = () => setAnchor(null);
    const inBar = (event: MouseEvent) => event.target instanceof Element &&
      event.target.closest('[data-slot="document-format-bar"]')?.getAttribute("aria-label") === appCopy.conversation.quotes.selectedText;
    const show = (event: MouseEvent) => {
      if (!selectionChanged.current || event.button !== 0 || event.ctrlKey || inBar(event)) return;
      const selection = window.getSelection();
      setAnchor(selection?.rangeCount && selectedQuotes().length
        ? selection.getRangeAt(0).getBoundingClientRect() : null);
    };
    const mouseDown = (event: MouseEvent) => {
      selectionChanged.current = false;
      if (!inBar(event)) hide();
    };
    const selectionChange = () => {
      selectionChanged.current = true;
      if (window.getSelection()?.isCollapsed) hide();
    };
    const keyDown = (event: KeyboardEvent) => { if (event.key === "Escape") hide(); };
    document.addEventListener("mouseup", show);
    document.addEventListener("mousedown", mouseDown);
    document.addEventListener("selectionchange", selectionChange);
    document.addEventListener("keydown", keyDown);
    window.addEventListener("scroll", hide, true);
    return () => {
      document.removeEventListener("mouseup", show);
      document.removeEventListener("mousedown", mouseDown);
      document.removeEventListener("selectionchange", selectionChange);
      document.removeEventListener("keydown", keyDown);
      window.removeEventListener("scroll", hide, true);
    };
  }, []);
  const copy = appCopy.conversation.quotes;
  return createPortal(<DocumentFormatBar label={copy.selectedText} anchor={anchor} actions={[
    { id: "quote", label: copy.quote, text: true, icon: <Quote size="sm" />, onPress: () => {
      quoteIntoComposer(selectedQuotes());
      setAnchor(null);
    } },
    { id: "copy", label: appCopy.common.copy, text: true, icon: <Copy size="sm" />, onPress: () => {
      void copySelection();
      setAnchor(null);
    } },
  ]} />, document.body);
}
