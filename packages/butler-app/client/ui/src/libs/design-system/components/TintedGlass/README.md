# TintedGlass

## What is this component
TintedGlass is the Butler design-system primitive for translucent glass
containers: an even, nearly opaque fill (86%) over a strong backdrop blur
(32px), a hairline and a soft shadow.

## When to use this component
Use TintedGlass for compact app surfaces that should inherit the Butler glass
language: popovers, menus, select content, tooltips and small floating panels.
The composer is `LiquidGlass`; cards in the conversation are `MessageCard`.

## Where to use this component
Use the component for normal app containers. For Radix-owned content elements,
apply `tintedGlassSurfaceClassName` to the existing content element so the
surface does not gain extra wrapper DOM.

## Why to use this component
It keeps the glass treatment consistent. The fill is the same from edge to edge,
so text reads alike anywhere on it, however tall the container grows. Only a
trace of colour comes through from behind.

## How to use this component
Import from the public design-system alias:

```tsx
import { TintedGlass, tintedGlassSurfaceClassName } from "@/butler-ds";
```

Use the component for owned containers:

```tsx
<TintedGlass radius="popover" padding="md">
  Panel content
</TintedGlass>
```

Use the class export for components that already own their content DOM:

```tsx
<SelectContent className={cn(tintedGlassSurfaceClassName, className)} />
```

## Who can use this component
Product engineers, design-system maintainers, and coding agents can use it when
building Butler client UI. Design-system maintainers own changes to the fill,
hairline, and blur contract.

## Best practice
- Keep the component on compact app surfaces rather than full-window panels.
- Prefer the class export when another primitive already owns the accessible
  content element.
- Keep child content independent; the glass effect belongs to the outer surface.
- Validate changes in DS Viewer over visible background text or marks.

## Wrong use cases
- Do not wrap Radix select, popover, menu, or dialog content with an extra
  TintedGlass element just for styling.
- Do not use TintedGlass as a decorative page section or landing-page card.
- Do not add gradients or fades to the fill; it is even by design.

## Tags
surface, glass, overlay, container, blur
