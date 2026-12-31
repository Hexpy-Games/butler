# QuotedPassage

A passage quoted in a draft or message. The list stacks passages in reading order.

| Export | Props |
| --- | --- |
| `QuotedPassageList` | `children` |
| `QuotedPassage` | `text`, `code`, `lines` (defaults to 2), `onOpen`, `openLabel`, `onRemove`, `removeLabel` |

Use `onOpen` to navigate to the source. The passage names the button, and `openLabel` describes what it does. Use `onRemove` with a label in an editable draft. Pass `code` for excerpts selected from a code block.
