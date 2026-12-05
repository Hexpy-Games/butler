# LibraryCard

Glossary: 저장 자료 카드 / saved item card (`LibraryCard`).

## What is this block
`LibraryCard` is one saved item card in the library (서랍), on a `Card` with a media slot: an image,
a quote, a document, a block preview or an icon at 16:10, a kind tag, the title with its source
and a ⋯ menu.

An item with no picture passes `{ kind: "icon", icon }` with its kind's DS icon at `2xl`; never draw per-format art.

An image is always whole (`contain`) and never spills. Once it loads, a
typical shape (width/height 0.75–2.4: a product card, a square crop, a page
view) spans the slot, letterboxed on the `--muted` matte. An extreme shape (a
page title or heading strip, a line of text, a tall column) would become a
full-width band of its page colour flush with the slot's edges, split by
matte bars, which reads as a spill; it sits inset on the matte with a
hairline frame instead. It stays hidden until its shape is known.

## Organizing
- `corner` holds separate small marks of one height, inset `--space-sm` from top and end. The published globe always comes last (rightmost). The marks step aside whenever the selection checkbox appears.
- `tags`: one line under the meta, the first `maxTags` (2) then “+N”; no tags, no line.
- `onSelectedChange` + `selectLabel`: a selection checkbox on the media's top-end corner (on hover or focus,
  always in `selectionMode`). In `selectionMode` a click on the card toggles selection; the click event is
  passed so the App can read ⌘/Shift for ranges.
- `editing`: the title row becomes a name field, all selected; Enter or leaving it commits, Escape cancels.
- `dragging` dims the card while the App draws its drag; `onDragPointerDown` starts that drag.
- The kind tag keeps a document preview's first line and a quote's first words clear.

## When to use this block
Use it in 3- or 4-column `Grid`s on the library page and the new-tab page.

## Container vs Presenter
The App maps saved items to media, title, meta and menu actions.

## Usage

```tsx
<Grid columns="4" gap="md">{items.map((item) => <LibraryCard key={item.id} media={item.media} title={item.title} meta={item.meta} tag={item.kind} menu={menu(item)} onOpen={() => open(item)} />)}</Grid>
```

## Accessibility
Media and title are one button named by the title; the menu is its own
button.

## Responsive behavior
The card fills its grid cell; the media keeps 16:10.

## Wrong use cases
- Do not make the whole card a button with the menu inside it.
- Do not pre-crop or pad element crops to 16:10; pass them as captured.

## Tags
library, scrap, card, grid

## Block scraps
`media={{ kind: "block", content }}` previews a block scrap with the block
itself: laid out 480px wide (a phone-wide answer column), scaled into the
16:10 media box from its top start corner, inert (no focus, no pointer), on the
raised surface, fading at the bottom edge. It renders only once the card comes
near the viewport, so a long 서랍 never lays out every block at once. Pass the
kind word as `tag` ("블록" / "Block").
