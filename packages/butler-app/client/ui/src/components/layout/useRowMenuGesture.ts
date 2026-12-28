import type { MouseEvent, PointerEvent } from "react";
import { useLongPressAction } from "./useLongPressAction.ts";

/**
 * A sidebar row opens its menu on a right-click or long press of its own header only. Events of the rows
 * nested under it, and of menus and dialogs portaled from it, also bubble here through React; they never
 * open this row's menu.
 */
export function useRowMenuGesture(openMenu: () => void) {
  const longPress = useLongPressAction(openMenu);
  const onHeader = (event: MouseEvent<HTMLDivElement>) =>
    Boolean(event.currentTarget.querySelector('[role="button"]')?.contains(event.target as Node));
  return {
    ...longPress,
    onPointerDown: (event: PointerEvent<HTMLDivElement>) => {
      event.stopPropagation();
      if (onHeader(event)) longPress.onPointerDown(event);
    },
    onContextMenu: (event: MouseEvent<HTMLDivElement>) => {
      if (!event.currentTarget.contains(event.target as Node)) return;
      event.preventDefault();
      event.stopPropagation();
      if (onHeader(event)) openMenu();
    },
  };
}
