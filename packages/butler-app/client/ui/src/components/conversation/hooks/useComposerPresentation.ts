import { useCallback, useEffect, useRef } from "react";
import type {
  FocusEvent,
  PointerEvent as ReactPointerEvent,
  RefObject,
} from "react";
import { useButlerStore } from "@/app/store";
import { useElementDraft } from "../../browser/browserElements";
import { useVoiceStore } from "../../voice/voiceStore";
import { useComposerStore } from "../composerStore";

export function useComposerPresentation({
  activeChatId,
  containerRef,
  protectedExpanded,
}: {
  activeChatId: string | null;
  containerRef: RefObject<HTMLDivElement | null>;
  protectedExpanded: boolean;
}) {
  const hasElements = useElementDraft(s => s.session === activeChatId && s.items.length > 0);
  const hasQuotes = useComposerStore((store) => store.quotes.length > 0);
  const draftSessionId = useComposerStore((store) => store.draftSessionId);
  const hasVoiceJob = useVoiceStore((store) => store.jobs.has(draftSessionId));
  const voicePopoverOpen = useVoiceStore((store) => store.downloadPopoverOpen);
  const collapse = useButlerStore((store) => store.settings.collapse_message_box);
  const engaged = useComposerStore((store) => store.engaged);
  const setEngaged = useComposerStore((store) => store.setEngaged);
  const internalPointerActive = useRef(false);
  useEffect(() => setEngaged(false), [activeChatId, setEngaged]);
  useEffect(() => {
    const releaseInternalPointer = () => {
      window.requestAnimationFrame(() => {
        window.requestAnimationFrame(() => {
          internalPointerActive.current = false;
        });
      });
    };
    const cancelInternalPointer = () => {
      internalPointerActive.current = false;
    };
    document.addEventListener("pointerup", releaseInternalPointer);
    document.addEventListener("pointercancel", cancelInternalPointer);
    return () => {
      document.removeEventListener("pointerup", releaseInternalPointer);
      document.removeEventListener("pointercancel", cancelInternalPointer);
    };
  }, []);
  useEffect(() => {
    const collapseOutside = (event: PointerEvent) => {
      const container = containerRef.current;
      if (
        !(event.target instanceof Node) ||
        container?.contains(event.target)
      ) {
        return;
      }
      // Folding moves the conversation, so a press that may select message text leaves the composer as it is.
      if (event.target instanceof Element && event.target.closest("[data-quote-source]")) {
        internalPointerActive.current = true;
        return;
      }
      if (container?.contains(document.activeElement)) {
        (document.activeElement as HTMLElement).blur();
      }
      setEngaged(false);
    };
    document.addEventListener("pointerdown", collapseOutside, true);
    return () =>
      document.removeEventListener("pointerdown", collapseOutside, true);
  }, [containerRef, setEngaged]);

  const onFocusCapture = useCallback(() => setEngaged(true), [setEngaged]);
  const onPointerDownCapture = useCallback(
    (_event: ReactPointerEvent<HTMLFormElement>) => {
      internalPointerActive.current = true;
      setEngaged(true);
    },
    [setEngaged],
  );
  const onBlurCapture = useCallback(
    (event: FocusEvent<HTMLFormElement>) => {
      const nextTarget = event.relatedTarget;
      if (
        !internalPointerActive.current &&
        (!(nextTarget instanceof Node) ||
          !event.currentTarget.contains(nextTarget))
      ) {
        setEngaged(false);
      }
    },
    [setEngaged],
  );

  return {
    expanded: !collapse || engaged || protectedExpanded || hasElements || hasQuotes || hasVoiceJob || voicePopoverOpen,
    onBlurCapture,
    onFocusCapture,
    onPointerDownCapture,
  };
}
