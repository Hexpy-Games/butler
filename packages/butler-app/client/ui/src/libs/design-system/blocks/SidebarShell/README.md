# SidebarShell

`density` (`compact`, `comfortable` (default), `touch`) sets row height, inline
padding, icon size, label gap, row spacing and trailing action targets for every
`NavRow` inside through tokens (`[data-sidebar-density]` in `tokens.css`:
`--sidebar-row-height`, `--sidebar-row-padding-inline`, `--sidebar-icon-size`,
`--sidebar-row-gap`, `--sidebar-row-spacing`, `--sidebar-action-size`).
Comfortable becomes touch on phones and coarse pointers. A single `NavRow` or
`NavRow` may take its own `density`.

The shell owns the sidebar surface: icon actions sized by the density with a
round hover surface, tight icon clusters, a transparent sticky header, heading
insets, tree indent, a spacing-only footer, and the `SidebarBrand` title row.
Product CSS never sets `--sidebar-*`, `--clickable-*`, `--icon-button-*` or
`--nav-*` properties; request a density or a shell prop instead.
Set `scrollFade={false}` when the scrolling content has opaque sticky headers
that should not fade at the viewport edge. The default fade remains unchanged.
For an all-menu scroll, put entry actions in `scrollHeader` and browse controls
in `stickyHeader`. Both use the same scrollbar as children. The sticky slot sits
below the fade and publishes its measured height as `--nav-sticky-offset` for
nested tree headers. No wheel interception or second scrollbar is needed.
The shell clips the child paint/hit-test area below the transparent sticky
header, including nested CollapsibleNavGroup branches. One passive scroll/RAF
measurement updates CSS variables, without React state or a second scrollbar.
Resize/structural changes refresh the boundaries; keyboard focus reveals a
clipped row, focus ring included, through the same scrollbar. Native sticky
owns branch push-off. The scroll frame keeps `--focus-ring-room` of paint room
on its inline start and block edges (content pads it back, rows keep their
place), and the sticky clips leave the same room on their other edges, so a
row's focus ring is never cut by the shell, its fades or a folder clip. With a
ring inside, each edge fade turns solid no further in than the scroll is from
that end (a scroll timeline, no frame lag), so a row focused back to a scroll
end keeps its whole ring; at rest the fades are unchanged.

## What is this component

`SidebarShell` is the responsive structural shell for Butler's left navigation.
It owns sidebar width, collapse motion, internal scrolling, titlebar spacing,
and footer separation.

## When to use this component

Use it when a product container needs the Butler left navigation frame. Compose
the actual navigation rows with `NavRow`, `NavSection`, and
`CollapsibleNavGroup`.

## Where to use this component

Use it at the app shell boundary. Do not use it inside panels, dialogs, or
settings sections.

## Why to use this component

It keeps the sidebar's glass-era sizing, scroll behavior, collapse motion, and
macOS traffic-control spacing consistent without reintroducing product CSS.

## How to use this component

Pass titlebar, fixed header, scroll content, and footer slots. Keep direct
navigation in the fixed header. Put project/session and chat sections in the
scroll content so only session-related navigation scrolls.

## Peek
Inside an AdaptiveShell peek (`leftPeek`), a `collapsed` SidebarShell still
shows its content: the peek card is the sidebar shown, whatever `collapsed`
the product passes for the docked state.

## Header row

The `titlebar` slot is the sidebar header row: `--titlebar-height` tall, its
content vertically centered and starting at `--sidebar-titlebar-leading`,
after the floating sidebar toggle (`ChromeFloatingToggleLayer`). The toggle is
a standard `IconButton` (`--chrome-floating-toggle-size`,
`--control-height-md`) centered in the row. Its left edge is
`--traffic-controls-width + --chrome-toggle-inset`: in a browser it lines up
with the sidebar rows (`--sidebar-padding-inline`, 14px); on macOS Electron it
sits after the 72px traffic-light reserve. `AdaptiveShell` picks the reserve
from its `data-chrome-environment`/`data-platform` attributes, and the toggle
keeps its place whether the sidebar is open or closed. Pass
`SidebarTrafficSpace` when the row has no brand. Product CSS never offsets the
brand or the toggle.

## Who can use this component

Frontend agents building Butler app chrome or sidebar variants.

## Best practice

Keep `SidebarShell` as layout only. Put row state and actions in
`NavRow`, `ButtonContainer`, `OverflowActionMenu`, or product containers.
Row fills are the surface's (see NavRow): the shell's ink tint inside
AdaptiveShell; otherwise `--selection-strong` (75% of `--selection`) and
`--selection`.

## List column (`surface="list"`)

Beside the rail the sidebar is one list: conversations, projects, or what a
project holds. `surface="list"` puts its title (`titlebar`: a `NavListTitle`) in
the window's title row and its rows on a card (`--shell-list-bg`) that meets the
content card, so the two read as one sheet with a hairline between them.
`header` takes a `NavListBar`. The rows are `NavList`'s. Pass
`scrollFade={false}`: a pinned section title is blurred instead.

### SidebarStage

`SidebarStage` goes between a list and what one of its rows holds. `path` says
where the list stands: `["projects"]` holds `["projects", id]`. Going in pushes
the list out to the left and brings the new one from the right; going back
returns it. It moves once, on `--motion-flight`, with no bounce. A change that is
neither in nor out (projects to conversations) swaps at once, and so does
everything under reduced motion. The list on its way out is inert.

```tsx
<SidebarStage path={project ? ["projects", project.id] : ["projects"]}>
  <SidebarShell surface="list" scrollFade={false} ariaLabel={title} titlebar={<NavListTitle>{title}</NavListTitle>}>{rows}</SidebarShell>
</SidebarStage>
```

The caller keeps each list's scroll position for the way back.

## Wrong use cases

Do not use this as a generic panel. Use `SurfacePanel` or `InspectorPanel`
instead. Do not put domain fetching or route selection into this block.

## Tags

sidebar, chrome, layout, responsive, navigation
