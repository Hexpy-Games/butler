import { useRef } from "react";
import type { ShowcaseGuidance } from "../../showcase";
import { cn } from "../../lib/utils";
import { Box } from "../Box";
import { tintedGlassSurfaceClassName } from "../TintedGlass";
import { Typo } from "../Typo";
import { LiquidGlassLens, liquidGlassSurfaceClassName } from "./index";
import styles from "./LiquidGlass.showcase.module.css";

// #region recipe: A surface and its lens
function GlassSurface({ children }: { children: string }) {
  const surface = useRef<HTMLDivElement>(null);
  return (
    <>
      <div ref={surface} className={cn(tintedGlassSurfaceClassName, liquidGlassSurfaceClassName, styles.surface)} data-radius="composer">
        <Typo.Body>{children}</Typo.Body>
      </div>
      <LiquidGlassLens surface={surface} />
    </>
  );
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "The composer's glass: frosted, bent along the rim, with light on the edge, at any size.",
  whenToUse: ["Inside the design system, for the one floating surface that is always on screen"],
  whenNotToUse: [
    { when: "A menu, popover, dialog or tooltip", use: "TintedGlass" },
    { when: "The message input of a screen", use: "ComposerCard" },
    { when: "A card in the conversation", use: "MessageCard" },
  ],
  recipes: [{ name: "A surface and its lens", description: "Both class names on the surface, the lens beside it. Without a lens the surface stays tinted glass.", render: () => <GlassSurface>Message</GlassSurface> }],
  doDont: [
    {
      do: { caption: "One surface over moving content.", render: () => <GlassSurface>Message</GlassSurface> },
      dont: { caption: "Still page content has nothing to bend.", render: () => <Box padding="md" surface="raised" radius="panel"><Typo.Body>Page content stays opaque</Typo.Body></Box> },
    },
  ],
  content: [
    "No copy of its own.",
    "The optics in lens.ts are one approved set of values, never props.",
    "A resize only moves the tiles, so a growing composer stays whole: no stretched corner, no crease.",
  ],
  accessibility: [
    "The lens is aria-hidden and takes no pointer events.",
    "--liquid-glass-tint keeps text readable over any content behind it; do not lower it.",
    "Browsers that cannot bend a backdrop show tinted glass.",
  ],
  tokens: ["--liquid-glass-tint", "--liquid-glass-edge", "--tinted-glass-shadow", "--composer-glass-bg", "--composer-glass-shadow"],
};
