import { useRef, type ReactNode } from "react";
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger, Grid } from "@/butler-ds";

export function PointMenu({ x, y, onClose, onClosed, children }: {
  x: number; y: number; onClose: (outside: Element | undefined) => void; onClosed?: () => void; children: ReactNode;
}) {
  const outside = useRef<Element>(undefined);
  return <DropdownMenu open onOpenChange={(open) => { if (!open) onClose(outside.current); }}>
    <DropdownMenuTrigger asChild>
      <Grid aria-hidden tabIndex={-1} ref={(node: HTMLElement | null) => {
        if (node) node.getBoundingClientRect = () => new DOMRect(x, y, 0, 0);
      }}>{null}</Grid>
    </DropdownMenuTrigger>
    <DropdownMenuContent sideOffset={0} align="start" onInteractOutside={(event) => {
      const target = event.detail.originalEvent.target;
      outside.current = target instanceof Element ? target : undefined;
    }}
      onCloseAutoFocus={(event) => { event.preventDefault(); if (!outside.current) onClosed?.(); }}>
      {children}
    </DropdownMenuContent>
  </DropdownMenu>;
}
