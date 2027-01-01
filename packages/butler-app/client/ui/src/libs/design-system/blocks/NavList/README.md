# NavList

## What is this block
The parts of one list column beside the app's rail: conversations, projects, or
what one project holds.

- `NavListRow`: a row. One line; two with `detail`.
- `NavListSection`: a part that folds (a plan, a group). A line runs from its
  icon to its last row and turns in to it, so what is inside is never in doubt.
- `NavListGroup`: a kind of thing the list holds (its works, its
  conversations), with how to add one.
- `NavListHeading`: a quiet label over a run of rows (a day).
- `NavListAdd`: the one row of an empty group; it adds the first.
- `NavListStatus`: how far a work is, as one ring that fills.
- `NavAttentionBadge`: waits for the person; the one filled mark in a list.
- `NavListTitle`: the column's title row, with its tools and, for a project, a
  menu to switch to a sibling.
- `NavListBar`, `NavListBarButton`: the buttons that leave the list (the list
  above, the page of the whole).
- `NavDropPanel`, `NavDropPanelItem`: where a dragged row can go, beside the
  list it left.

## When to use this block
Use it inside `SidebarShell surface="list"`. For a menu of places or a sidebar
that mixes entries and trees, use `NavRow`, `NavSection` and
`CollapsibleNavGroup`.

## Container vs Presenter
Presenter. The container owns the records, filters, folding, drag and routes.

## Rows
Every row has the same height, sections included: 14px medium on a 20px line
with 12px above and below. Inside a section a row is the same row, narrower: it
starts past the section's line, so its fill never crosses the line. `indent` is
the number of sections it is inside of, three at most.

The fills are the shell's (`--nav-hover-bg`, `--nav-selected-bg`; see `NavRow`).
Nothing in the list is filled at rest, so a selected row is never a second tint
on a group.

A section's title row stays in view while its rows scroll. Only then does it
get a ground, blurred.

## Order in a column
1. `NavListTitle`: the name of what is listed, on the window's title row.
2. `NavListBar`: only inside something (a project): back, then its page.
3. Groups, each with its sections and rows.

The filter is an icon button in `tools`, never a tint or a row of chips: the
list is what counts. Sorting lives in another menu, so choosing one never
changes the other.

## Usage
```tsx
<SidebarShell surface="list" ariaLabel={project.title}
  titlebar={<NavListTitle menuLabel={t("switch")} menu={siblings} tools={tools}>{project.title}</NavListTitle>}
  header={<NavListBar>
    <NavListBarButton icon={<ArrowLeft />} label={t("projects")} onClick={back} />
    <NavListBarButton icon={<LayoutDashboard />} label={t("dashboard")} active={onDashboard} onClick={openDashboard} />
  </NavListBar>}>
  <NavListGroup title={t("works")} actions={addWork}>
    <NavListSection icon={<ListChecks />} title={plan.title} expanded={open} onToggle={toggle}>
      <NavListRow indent={1} mark={<NavListStatus status="in_progress" />} title={work.title} description={t("in_progress")} onClick={openWork} />
    </NavListSection>
  </NavListGroup>
</SidebarShell>
```

## Trailing slot
`actions` takes a `NavRowSwap`: a time or a status at rest, the row menu on
hover and keyboard focus. At rest the menu takes no width, so the title runs up
to the time.

## Accessibility
- A row is a button named by its title; `description` says what the mark shows
  and `unread` what the dot means.
- The open row carries `aria-current`; a section `aria-expanded`. When a folded
  section holds something the user should know, such as an unread reply, pass
  `description`: it is read after the title.
- A group is a region named by its title.
- The drop panel is for the pointer. Moving a row must also be possible from its
  menu.

## Responsive behavior
Fills the column. Titles truncate before the trailing slot.

## Wrong use cases
- Do not nest a list of a list in one column: open what a row holds with
  `SidebarStage`.
- Do not colour the marks by kind. Only work under way takes the accent.
- Do not add a count, a chip and a time to one row; the trailing slot holds one.

## Tags
navigation, list, sidebar, column, section, tree, status, drag, drop
