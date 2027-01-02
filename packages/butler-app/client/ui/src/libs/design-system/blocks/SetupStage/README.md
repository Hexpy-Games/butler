# SetupStage

## What is this block
First-run onboarding without a card: Butler asks one large question at a time
on the riso print, in the composition of the new-chat screen (three dots, the
mark hanging beside the title, answers on the same left edge).

## Parts and props

| Export | Props |
| --- | --- |
| `SetupStage` | `title` (names the region), `tone`, `intro`, `introHeld`, `stepKey`, `part` (0 to 2), `partLabel`, `windowControls`, `embedded` |
| `SetupStageStep` | `title`, `titleId`, `size` (`greeting` or `question`), `description`, `children`, `onBack` with `backLabel`, `footerStart`, `actions`, `contentKey`, `spoken` with `spokenAt` |
| `SetupStageLine` | Two fields and an action on one line |
| `SetupStageSheet` | A narrower column; `size="field"` for one short field |
| `SetupAnswers` | `columns` (2, 3, 4), `multiple`, `dense`, `label` or `labelledBy` |
| `SetupAnswer` | `title`, `icon`, `description`, `selected`, `multiple`, `disabled` with `meta`, `onClick` |
| `SetupAnswerGroup` | `title`, `id`: a heading above its answers |
| `SetupFacts` | `facts` (`label`, `value`): the last screen's cards |
| `landFromSetup` | `(update: () => void \| Promise<void>): Promise<void>` |

## How it moves
- A new `stepKey` sends the old question away first (the picked answer last),
  then the new one arrives. The mark and dots stay. The print closes in on a
  shorter question only after the old text has gone. The stage scrolls back to
  its top.
- To let the picked answer linger, the host renders the pick before it changes
  `stepKey` (with React, `flushSync` the selection).
- Give each step a `titleId`: the title takes focus. Without it focus is lost
  on a step change.
- The first entrance (`intro`) is decided when the stage first shows and does
  not replay. `intro="full"` lands the inked mark on the stage mark at its size.
- `landFromSetup` runs a view transition into the new-chat screen: mark, title,
  sidebar and suggestion rail. The leaving screen stays opaque until the next
  one covers it. `SetupStage`, `PromptSuggestionList` and the
  `AdaptiveShell` rail name their own elements while
  `html[data-setup-landing]` is set. Without view transitions or under reduced
  motion the update just runs. The returned promise is the update's result, so
  the caller handles a failure.

## Keyboard
A one-pick group has one tab stop (the picked answer, else the first). Arrow
keys move focus and never pick; Enter or Space picks. Checkbox answers are
ordinary tab stops.

## Wrong use cases
Do not use it for settings or for setup inside the app shell.

## Tags
setup, first-run, onboarding, question, answers
