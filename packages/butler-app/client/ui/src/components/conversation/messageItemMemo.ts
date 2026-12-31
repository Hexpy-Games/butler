import { footerMetaEqual } from "./messageFooterMeta";
import type { MessageItemProps } from "./messageItemTypes";
import { stewardProgressEqual } from "./stewardParentProgressProjection";

export function areMessageItemPropsEqual(
  previous: MessageItemProps,
  next: MessageItemProps,
): boolean {
  return previous.message === next.message &&
    previous.liveActivity === next.liveActivity &&
    previous.turnLiveBelow === next.turnLiveBelow &&
    previous.topOffset === next.topOffset &&
    previous.copied === next.copied &&
    previous.entering === next.entering &&
    footerMetaEqual(previous.footerMeta, next.footerMeta) &&
    previous.onCopyAssistantMessage === next.onCopyAssistantMessage &&
    previous.onCopyContextMenuText === next.onCopyContextMenuText &&
    previous.rowVirtualizer === next.rowVirtualizer &&
    stewardProgressEqual(previous.stewardProgress, next.stewardProgress) &&
    previous.showExternalNotice === next.showExternalNotice &&
    previous.importedThroughProgram === next.importedThroughProgram &&
    previous.virtualRow.index === next.virtualRow.index &&
    previous.virtualRow.start === next.virtualRow.start &&
    previous.virtualRow.size === next.virtualRow.size;
}
