# Dropdown Menu

## What is this component
Dropdown Menu is a Butler design-system component for building consistent client UI without reaching into domain components or raw implementation details.

## When to use this component
Use Dropdown Menu when the interface needs the behavior implied by its name and when a shared Butler token, spacing, interaction, or accessibility contract should stay consistent across the app.

## Where to use this component
Use it in app-client domain components, routes, visual harnesses, and feature surfaces through `@/butler-ds`. Keep direct imports from this component directory inside the design-system package only.

## Why to use this component
It centralizes the visual contract, responsive behavior, and accessibility defaults so agents can build new UI without inventing parallel styles.

## How to use this component
Import from the public design-system alias:

```tsx
import { DropdownMenu } from "@/butler-ds";
```

Prefer token-backed spacing and responsive composition. Check its showcase and usage guidance in the DS Viewer before using it in a domain flow.

## Highlight
The highlighted item (pointer or keyboard, always one) is a solid accent fill
with white text, icon and badge; items are 26px high at 13px. Do not colour an
item's icon or text: the fill takes them all white.

## Presentation
`presentation="auto"` opens the content as a `BottomSheet` below 768px and
anchored above; `"sheet"` always opens a sheet; `"popover"` (the app-wide
default, `DEFAULT_OVERLAY_PRESENTATION`) stays anchored. A sheet keeps the
same items, keyboard and dismissal. See `BottomSheet`.

## Who can use this component
Product engineers, design-system maintainers, and coding agents can use it when building Butler client UI. Design-system maintainers own changes to its API and visual contract.

## Best practice
- Compose it with other `@/butler-ds` components before adding bespoke CSS.
- Keep layout fluid; do not assume a fixed desktop width.
- Check at iPhone-width mobile, tablet-ish, and desktop viewports.
- Keep domain data, app state, and business decisions outside this component.

## Wrong use cases
- Do not use Dropdown Menu as a domain-specific component with embedded feature logic; create a domain component under `src/components` and compose this component instead.
- Do not import from `@/butler-ds/shadcn/ui` in app code; import from `@/butler-ds` so the public API remains stable.
- Do not lock dimensions to pixel-perfect desktop-only widths. Use responsive containers, intrinsic sizing, and tokens.

## Tags
menu, command, navigation

## Partial checks
`DropdownMenuCheckboxItem` takes `checked="indeterminate"` for a value some of the selected items have (a bulk tag
menu): it shows a dash instead of the check; choosing it applies the value to all.
