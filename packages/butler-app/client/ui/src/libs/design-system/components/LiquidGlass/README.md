# LiquidGlass

## What is this component
`LiquidGlassLens` turns one floating surface into Liquid Glass: it frosts what
is behind the surface, bends it along the rim like a thick pane, and draws the
light on the edge. `liquidGlassSurfaceClassName` marks the surface. The
composer (`ComposerCard`) is its one use.

## When to use this component
Use it for a single floating surface that stands over moving content and is
always on screen. Everything else that floats (menus, popovers, tooltips,
dialogs) stays `TintedGlass`.

## Where to use this component
Only inside the design system. Product code uses `ComposerCard`; it never
mounts a lens of its own.

## Why to use this component
The bend is measured at the corners, so the surface can grow to any size
without stretching it. A resize moves and scales eight cached tiles and draws
nothing new; only another display density makes new images.

## How to use this component
Put both class names on the surface and render the lens beside it:

```tsx
<form ref={ref} className={cn(tintedGlassSurfaceClassName, liquidGlassSurfaceClassName, styles.card)}>…</form>
<LiquidGlassLens surface={ref} />
```

- The surface needs a border radius and `position: relative`. The lens reads
  the radius from the element.
- Until the lens is ready, and in a browser that cannot bend a backdrop with an
  SVG filter (Safari, Firefox), the surface keeps its `TintedGlass` look. Both
  states must read well.
- The surface trades its 1px border for 1px padding, so its content never moves
  when the lens arrives.
- `lens.ts` holds the approved optics (`LENS`). They are one set of values, not
  props. `--liquid-glass-tint` is the fill, and `--liquid-glass-edge` the faint
  outline: light theme only, because white glass on white has no edge.

## Who can use this component
Design-system maintainers. A new use needs the owner's approval.

## Best practice
- One lens on a screen. A backdrop filter is repainted with everything that
  moves behind it.
- Judge a change over text and over a wallpaper, in both themes, at one line
  and fully grown.
- Compare the same surface with the lens off: scrolling and typing must stay at
  the display's refresh rate.

## Wrong use cases
- Do not use it on cards, rows, panels or anything inside the conversation.
- Do not nest one glass surface in another.
- Do not tune the optics per surface.

## Tags
surface, glass, liquid glass, lens, refraction, composer, blur
