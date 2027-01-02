# MessageCard

## What is this block
`MessageCard` is every card Butler puts in the conversation: a plan, a
proposal, changed files, a failure, a delegated work. One icon column, one
title line, one quiet line under it, then the content on the title's text edge.
It is a `Card surface="message" radius="lg"`: a nearly opaque fill over the
blurred conversation background, no outline and no shadow.

## When to use this block
Use it when an answer or a turn needs a block of its own with a title: something
to open, decide, or expand.

## Container vs Presenter
Presenter. The container maps the record to `title`, `detail`, `icon` and
`tone`, and owns open, toggle and the decision buttons.

## Props
| Prop | Use |
| --- | --- |
| `icon`, `tone` | What the card is, or how it stands: `neutral`, `accent`, `success`, `danger`. The tone colours the icon only. Without an icon the title takes its place. |
| `title` | One line, truncated. |
| `detail` | The quiet line under the title. |
| `actions` | Controls at the end of the title line. An icon button's glyph ends on the content's edge. |
| `onOpen` | The title line opens something. |
| `expanded`, `onToggle` | The title line shows and hides the content; a chevron follows the title. |
| `headerLabel` | Accessible name of a title line that opens or toggles. |
| `content` | `text` (default): under the title. `rows`: rows that bring their own inline padding, so their labels meet the title's edge and their fill stays off the card's. |
| `footer` | Decision buttons at the card's end, primary last. |

## Usage
```tsx
<MessageCard icon={<ListChecks size="lg" />} title={plan.title} detail={plan.summary} onOpen={open}
  footer={<><Button size="sm" variant="secondary" text={t("revise")} /><Button size="sm" text={t("approve")} /></>} />
```

## Buttons on the card
`Card surface="message"` gives secondary buttons their own fill
(`--message-card-control`), so they read on the card. Use `variant="secondary"`,
never `outline`: nothing in the conversation is outlined.

## Accessibility
The title line is one button when it opens or toggles; a toggle carries
`aria-expanded` and `aria-controls`, and its content is a labelled region.
`actions` sit beside that button, never inside it.

## Responsive behavior
Fills its column. The title truncates before the actions; the footer wraps.

## Wrong use cases
- Do not put a card inside a card; use rows (`content="rows"`).
- Do not use it for page or dashboard items; use `Card`.
- Do not use it for a question or an approval; `ComposerQuestionPanel` and
  `ComposerDecisionPanel` with `placement="conversation"` share its edges.
- Do not add a border or a tint for status; the icon's tone and the words say it.

## Tags
message, card, conversation, plan, proposal, result, borderless
