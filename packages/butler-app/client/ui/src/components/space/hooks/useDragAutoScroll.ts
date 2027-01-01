import { useEffect, type RefObject } from "react";

const EDGE = 64;
const STEP = 18;

/** While a row is dragged, the list scrolls as the pointer nears its top or bottom. */
export function useDragAutoScroll(scrollRef: RefObject<HTMLDivElement | null>, dragging: boolean) {
  useEffect(() => {
    const scroll = scrollRef.current;
    if (!dragging || !scroll) return;
    let pointer: { x: number; y: number } | null = null;
    let frame = 0;
    const track = (event: DragEvent) => { pointer = { x: event.clientX, y: event.clientY }; };
    const clear = () => { pointer = null; };
    const step = () => {
      if (pointer) {
        const rect = scroll.getBoundingClientRect();
        if (pointer.x >= rect.left && pointer.x <= rect.right && pointer.y >= rect.top && pointer.y <= rect.bottom) {
          const up = Math.max(0, Math.min(1, (rect.top + EDGE - pointer.y) / EDGE));
          const down = Math.max(0, Math.min(1, (pointer.y - (rect.bottom - EDGE)) / EDGE));
          scroll.scrollTop += Math.round((down - up) * STEP);
        }
      }
      frame = requestAnimationFrame(step);
    };
    document.addEventListener("dragover", track, true);
    document.addEventListener("drop", clear, true);
    document.addEventListener("dragend", clear, true);
    frame = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener("dragover", track, true);
      document.removeEventListener("drop", clear, true);
      document.removeEventListener("dragend", clear, true);
    };
  }, [dragging, scrollRef]);
}
