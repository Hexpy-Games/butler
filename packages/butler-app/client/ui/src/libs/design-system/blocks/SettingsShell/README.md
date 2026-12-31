# SettingsShell

Glossary: 설정 화면 / settings screen (`SettingsShell`).

## What is this component
SettingsShell provides the two-region settings layout: navigation sidebar and scrollable detail area.

## When to use this component
Use it for full settings surfaces that switch between sections.

## Where to use this component
Use it at the settings view boundary. Keep each section's fields in SettingsField or FormSection blocks.

## Why to use this component
It centralizes responsive settings geometry and prevents product CSS from owning layout.

## How to use this component
Pass already-rendered sidebar and detail nodes. The product container decides active section and data.

The sidebar slot is bounded by the available shell height on desktop and mobile.
Keep back navigation and search fixed above a filling `ScrollArea` for category
navigation. Use `NavSection` headings for search and category groups so their
indentation and typography stay consistent. The scrolling list must be outside
Electron drag regions and keep its last item reachable in short windows.

### Spacing

The detail content stacks settings sections with `--settings-section-gap`
(40px at every width): the space from one card to the next section header.
It is at least 3x the header -> card gap (`--settings-section-header-gap`,
12px), so each section header visibly belongs to the card below it (see
`FormSection`), and at least 1.5x `--settings-field-gap` (24px), the gap
between fields inside a card.

### Page header and sections

Pass `pageTitle` and `pageDescription` (the copy `detailHeader` shows). The
detail content is wrapped in a `SettingsPageProvider`: a section title that
repeats the page title throws in dev builds and a section description that
repeats the page description is dropped, so a page never reads its title
twice (`repeatsSettingsCopy`). The page header shows only the title and
description (plus a subpage breadcrumb); section actions live in section
headers.

## Who can use this component
Butler client settings containers and design-system fixtures.

## Best practice
Keep sidebar items presentational and drive selection from the container.

Inside `AdaptiveShell frame="cards"` (docked) the active settings screen puts
its navigation on the shell surface and its detail pane in a card under the
48px title row, inset `--shell-card-inset` from the window; the title-row drag
lane above the card is unchanged. The card fills with
`--shell-settings-card-bg`: the settings surface (`--settings-bg`) in light, so
FormSection cards keep their contrast, and the card surface in dark. Its
navigation rows take the shell's row fills (`--sidebar-hover-bg` /
`--sidebar-selected-bg` as `--nav-hover-bg` / `--nav-selected-bg`; see
NavRow).

### In a window of its own (`windowed`)

The desktop app opens settings as a modal window over the main one; the browser
and the phone keep the screen. `windowed` lays the shell out for it:

- The navigation stands on the window's material, 220px wide, with 36px rows in
  the lists' text (15px, medium).
- The page title sits in the title row, on the window buttons' centre line, at
  the app title's size. It starts where the section titles and the cards start:
  one left edge for the whole page. The page description is not shown.
- Section titles are 15px and quiet, flush with their card.
- Cards are the conversation's: a fill without an outline.
- Every item of a card is a row of its own: a hairline between two, with the
  same 12px above and below it as at the card's edges.

### Page actions

A page that saves explicitly passes `footer` to `SettingsPage`. The shell shows
it as a bar from edge to edge along the bottom of the detail pane, under a
hairline. It is outside the scrolling content (`SettingsFooterSlot`), so it
never moves and nothing passes behind it.

## Wrong use cases
Do not use it for inspector panels or project dashboards. Use InspectorPanel or dashboard blocks instead.

## Tags
settings, shell, responsive, navigation, layout
