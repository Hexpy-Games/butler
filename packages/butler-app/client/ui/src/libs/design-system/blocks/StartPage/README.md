# StartPage

## What this component is

The content of an empty browser tab. `StartPage` holds an untitled shortcut section, followed by recent pages and pages Butler found.

## How to use this component

Place `StartPage` directly in the page scroller. Use a `StartSection` and `StartGrid` for each group. The `tiles` grid takes `StartSiteTile` shortcuts. The `pages` and `finds` grids take `StartPageCard` previews. Set `sparse` for a page containing only shortcuts.

## Who can use this component

The browser new-tab page supplies its bookmark, folder, recent-page and conversation data and handles navigation.

## Best practice

Show only populated sections. A card without a preview uses its site icon or initial. Pass `size="lg"`, the citation sentence and a separate conversation action for a found page.

## Wrong use cases

Use `HistoryRow` for a dated browsing history list.

## Tags

browser, shortcuts, history, previews
