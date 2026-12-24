import type { ShowcaseGuidance } from "../../showcase";
import { Box } from "../../components/Box";
import { Stack } from "../../components/Stack";
import { Typo } from "../../components/Typo";
import { ScrollArea } from "./ScrollArea";

const ROWS = Array.from({ length: 10 }, (_, index) => `Turn ${index + 1}: read the settings pages.`);

// #region recipe: Bounded transcript
function Transcript() {
  return (
    <ScrollArea maxHeight="xs">
      <Stack gap="sm">{ROWS.map((row) => <Typo.Body key={row}>{row}</Typo.Body>)}</Stack>
    </ScrollArea>
  );
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "A scroll container with the shared edge fades and the shared scrollbar on its scrolling axis.",
  whenToUse: ["Any region that scrolls inside a fixed height or width"],
  whenNotToUse: [
    { when: "The whole page scrolls", use: "ManagementPage" },
    { when: "A sidebar list", use: "SidebarShell" },
  ],
  recipes: [{ name: "Bounded transcript", description: "Cap it with maxHeight (xs 180px, sm 320px), keep a floor with minHeight (xs 96px) or let it fill; the fades follow the scroll position.", render: () => <Transcript /> }],
  doDont: [
    {
      do: { caption: "Fades only on edges that still have content.", render: () => <Transcript /> },
      dont: { caption: "Content without a ScrollArea grows the page instead of scrolling.", render: () => <Box padding="none"><Stack gap="sm">{ROWS.map((row) => <Typo.Body key={row}>{row}</Typo.Body>)}</Stack></Box> },
    },
  ],
  content: ["Content ends on the column edge whether it fits or overflows, with overlay or classic scrollbars: the scrollbar lane sits past that edge, so rows never reach into it.", "No gutter is reserved for a scrollbar that is not drawn: a classic scrollbar takes its width only while the content overflows, and the content gives back exactly the width this scroller's own scrollbar takes, never the document-wide --scrollbar-width (macOS can switch to overlay scrollbars after it is measured), so a selected row keeps the same inset on both sides.", "bleed=\"inline-end\" puts the scrollbar in the inspector gutter; windowDrag=\"no-drag\" keeps a scroller inside a drag region scrollable.", "The scrollbar brightens and widens under the pointer inside its fixed lane, so the content never moves.", "No copy of its own."],
  accessibility: ["Scrollable regions that hold focusable content need no tabIndex; otherwise give them a label and tabIndex=0.", "A focused control too large for the area (a long code frame) cannot show its whole ring, so the area draws the ring inset on itself and drops its fades until focus leaves; focus stays on the control."],
  tokens: ["--scroll-fade-size", "--scroll-area-max-height-xs", "--scroll-area-min-height-xs", "--scrollbar-thumb", "--scrollbar-thumb-hover", "--scrollbar-lane"],
};
