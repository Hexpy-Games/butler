/** A window this wide or wider shows the list and the conversation side by side. */
export const SPLIT_MIN_WIDTH = 600;

export type SplitInput = { width: number; height: number; halfOpen: boolean; sidebarWidth: number; hairline: number; leadingInset: number };
export type SplitLayout = { split: false } | { split: true; leftWidth: number; separatorVisible: boolean };

export function splitLayout({ width, height, halfOpen, sidebarWidth, hairline, leadingInset }: SplitInput): SplitLayout {
  if (width < SPLIT_MIN_WIDTH) return { split: false };
  // A half-open hinge in a window wider than tall folds between two columns: split evenly so the fold is the divider.
  if (halfOpen && width > height) return { split: true, leftWidth: (width - hairline) / 2, separatorVisible: false };
  return { split: true, leftWidth: sidebarWidth + leadingInset, separatorVisible: true };
}
