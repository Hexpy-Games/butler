# NavRail

## What is this block
`NavRail` is the app's places as one column of icons at the window's leading
edge. `NavRailItem` is a place; `NavRailMark` is Butler's own mark for the first
one, the general conversation. `footer` holds what is not a place (an update,
settings) at the bottom.

## When to use this block
Once, inside `AdaptiveShellRail` in an `AdaptiveShell rail`. The list a place
opens stands beside it in the sidebar column (`SidebarShell surface="list"`,
`NavList`).

## Container vs Presenter
Presenter. The container maps routes to `active`, unread work to `notice` and
the click to a place or its list.

## Items
- The icon is 22px in a 44 by 42px target, centred on the rail. `label` is its
  name and its tooltip.
- `tone` gives a place its hue: `indigo` conversations, `lavender` projects,
  `green` schedules, `sky` browser, `violet` library. Butler's mark and the
  footer stay in the text colour. No hue is red, orange or amber: those mean
  error and warning.
- `notice` puts a dot on the icon and names it for assistive technology.
- `onRest` is called when a mouse rests on the item for 120ms. Pass it while the
  list is folded, to show that list over the content; the tooltip then stays
  out of the way.

## Usage
```tsx
<AdaptiveShellRail>
  <NavRail ariaLabel={t("places")} footer={<NavRailItem label={t("settings")} icon={<Settings />} onClick={openSettings} />}>
    <NavRailItem label={t("butler")} icon={<NavRailMark />} active={onGeneral} onClick={openGeneral} />
    <NavRailItem label={t("chats")} icon={<GeneralChat />} tone="indigo" active={listed === "chats"} notice={unread ? t("unread") : undefined} onClick={showChats} />
  </NavRail>
</AdaptiveShellRail>
```

## Accessibility
A `nav` named by `ariaLabel`. The open place has `aria-current="page"`; a
disabled one stays focusable, so its label can say why.

## Responsive behavior
The shell shows the rail at every width it has room for a sidebar; the rail
scrolls nothing, so keep it to about seven places.

## Wrong use cases
- Do not put actions in it (new chat, search); they belong to a list's title.
- Do not colour icons inside a list. The hues are for places only.
- Do not add text under the icons.

## Tags
navigation, rail, icons, places, sidebar, shell
