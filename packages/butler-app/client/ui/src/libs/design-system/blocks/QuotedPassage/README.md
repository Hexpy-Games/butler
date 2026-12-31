# QuotedPassage

A passage quoted in a draft or message. The list stacks passages in reading order.

| Export | Props |
| --- | --- |
| `QuotedPassageList` | `children` |
| `QuotedPassage` | `text`, `code`, `lines` (defaults to 2), `onOpen`, `openLabel`, `onRemove`, `removeLabel` |

Use `onOpen` with a label for navigation to the source and `onRemove` with a label in an editable draft. Pass `code` for excerpts selected from a code block.
