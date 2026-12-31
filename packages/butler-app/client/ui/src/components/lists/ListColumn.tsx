import { useLayoutEffect, useRef, type ReactNode } from "react";
import { SidebarShell } from "@/butler-ds";
import { useButlerStore } from "@/app/store";
import { useSpaceDrag } from "@/app/space/drag";
import { useDragAutoScroll } from "../space/hooks/useDragAutoScroll";

/** How far each list was scrolled, for the way back. */
const scrolled = new Map<string, number>();

/** One list beside the rail: its title, the ways out of it (`bar`) and its scrolling rows. */
export function ListColumn({ label, title, bar, children }: { label: string; title: ReactNode; bar?: ReactNode; children: ReactNode }) {
  const leftOpen = useButlerStore(s => s.leftOpen);
  const dragging = useSpaceDrag(s => s.source !== null);
  const scrollRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const list = scrollRef.current!;
    list.scrollTop = scrolled.get(label) ?? 0;
    return () => { scrolled.set(label, list.scrollTop); };
  }, []);
  useDragAutoScroll(scrollRef, dragging);
  return <SidebarShell surface="list" scrollFade={false} collapsed={!leftOpen} scrollRef={scrollRef} ariaLabel={label} titlebar={title} header={bar}>{children}</SidebarShell>;
}
