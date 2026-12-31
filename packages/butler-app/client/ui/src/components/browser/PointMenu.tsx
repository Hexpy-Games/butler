import type { ReactNode } from "react";
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger, Grid } from "@/butler-ds";

export function PointMenu({ x, y, onClose, onClosed, children }: {
  x: number; y: number; onClose: () => void; onClosed?: () => void; children: ReactNode;
}) {
  return <DropdownMenu open onOpenChange={(open) => { if (!open) onClose(); }}>
    <DropdownMenuTrigger asChild>
      <Grid aria-hidden tabIndex={-1} ref={(node: HTMLElement | null) => {
        if (node) node.getBoundingClientRect = () => new DOMRect(x, y, 0, 0);
      }}>{null}</Grid>
    </DropdownMenuTrigger>
    <DropdownMenuContent sideOffset={0} align="start" onCloseAutoFocus={(event) => { event.preventDefault(); onClosed?.(); }}>
      {children}
    </DropdownMenuContent>
  </DropdownMenu>;
}
