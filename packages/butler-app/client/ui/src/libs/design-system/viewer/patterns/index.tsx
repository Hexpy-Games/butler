import { StartupPreview } from "./StartupPreview";
import type { ReactNode } from "react";
import type { ShowcaseRenderContext } from "../../showcase";
import { AdaptiveBreakpoints, DropZoneDiagram, GlassOverContent, KoreanWrapping, SettingsRamp } from "./demos";

type AppLocale = ShowcaseRenderContext["locale"];

export interface PatternStoryRef {
  /** Showcase entry id, e.g. "blocks/FormSection". */
  entry: string;
  story: string;
}

export interface PatternDefinition {
  id: string;
  title: string;
  summary: string;
  rules: string[];
  /** Tokens the pattern is built on. */
  tokens: string[];
  /** Live stories reused from showcases (no copied fixtures). */
  live: PatternStoryRef[];
  demo?: (locale: AppLocale) => ReactNode;
}

export const PATTERNS: PatternDefinition[] = [
  {
    id: "startup", title: "Desktop startup", summary: "Real stages, data-paint handoff and recoverable failure.",
    rules: ["The native window follows the OS theme.", "Use the toolbar to compare light/dark and reduced motion.", "Retry and log export here are preview actions."],
    tokens: ["--surface-base", "--font-body"], live: [],
    demo: (locale) => <StartupPreview locale={locale.startsWith("ko") ? "ko" : "en"} />,
  },
  {
    id: "tinted-glass",
    title: "Tinted glass",
    summary: "Floating surfaces (popovers, menus, tooltips, dialogs) are an even, nearly opaque glass over the screen; the composer is Liquid Glass, whose rim bends what passes behind it.",
    rules: [
      "Only floating layers are glass. Page content stays opaque; cards in the conversation have their own blurred fill (see Conversation cards).",
      "The composer is the one Liquid Glass surface; never put the lens on a menu or a card.",
      "Use TintedGlass or the DS overlay components; never hand-roll backdrop-filter.",
      "Glass keeps the hairline edge and shadow from --tinted-glass-* tokens in both themes.",
    ],
    tokens: ["--tinted-glass-bg", "--tinted-glass-filter", "--tinted-glass-shadow", "--liquid-glass-tint", "--liquid-glass-edge"],
    live: [{ entry: "components/TintedGlass", story: "Composer surface" }, { entry: "components/TintedGlass", story: "Popover surface" }],
    demo: (locale) => <GlassOverContent locale={locale} />,
  },
  {
    id: "conversation-cards",
    title: "Conversation cards",
    summary: "Everything Butler puts between messages (work, results, questions, approvals, session details) is one kind of card: a blurred fill, no outline, one inset and one text edge.",
    rules: [
      "Use MessageCard, or Card surface=\"message\" for a block with its own layout; never add a border to tell cards apart.",
      "Icons stand in one column and all text on one edge, 16px from the card's sides.",
      "Inside a card nothing is a card again: rows, spacing and at most a tinted box for quoted content.",
    ],
    tokens: ["--message-card-bg", "--message-card-filter", "--message-card-inset", "--message-card-text", "--content-box-bg"],
    live: [{ entry: "blocks/MessageCard", story: "To decide" }],
  },
  {
    id: "scroll-fade",
    title: "Scroll edge fade",
    summary: "Content clipped at a scroll edge fades out; the fade appears only on edges that still have content, so clipping reads as scroll affordance.",
    rules: [
      "Every scrollable area uses ScrollArea (or useScrollEdges + scroll-fade.css); never copy a mask.",
      "Exceptions: the message list and a docked aside, whose cards blur what is behind them (a mask would hide it), and list columns, which are cut at the window's edge.",
      "Fades react to scroll position: none at the top boundary, none at the bottom boundary.",
      "Keep enough edge padding that text never sits inside the fade at rest.",
      "A focus ring inside: each fade turns solid --focus-ring-room sooner, so a control at an edge keeps its whole ring.",
      "A focused control larger than the area its scroller shows: the scroller draws the ring inset on itself, the control's ring and the fades turn off until focus leaves.",
    ],
    tokens: ["--scroll-fade-size", "--focus-ring-room"],
    live: [
      { entry: "blocks/ScrollArea", story: "Vertical with edge fades" },
      { entry: "blocks/SidebarShell", story: "Scrolling list with sticky filter" },
      { entry: "blocks/TabRail", story: "Shelf: needs you, busy, error, +2" },
    ],
  },
  {
    id: "adaptive-shell",
    title: "Adaptive shell and breakpoints",
    summary: "One shell adapts from phone to desktop: side panels are drawers over a scrim on compact widths and columns beside the workspace when there is room.",
    rules: [
      "Compose screens inside AdaptiveShell; never add viewport media queries in product CSS.",
      "Phones (≤ 640px) and coarse pointers get 44px touch targets and the touch sidebar density.",
      "Check 320, 375, 430, app and wide in the toolbar before shipping a screen.",
    ],
    tokens: ["--adaptive-drawer-width", "--adaptive-inspector-width", "--adaptive-panel-duration", "--control-hit-target", "--touch-target"],
    live: [{ entry: "blocks/AdaptiveShell", story: "Sidebar, workspace and inspector" }],
    demo: () => <AdaptiveBreakpoints />,
  },
  {
    id: "rail-and-list",
    title: "Rail and list column",
    summary: "The app's few places stand as icons on a rail; the open place's list stands beside it, one list at a time.",
    rules: [
      "A place is an icon on the rail (NavRail); an action belongs in its list's title row.",
      "Never two lists side by side: open what a row holds with SidebarStage, which pushes left going in and right coming back, without a bounce.",
      "What belongs to a plan or a group stands inside a line that turns in to its last row; fills stay inside that line.",
      "The buttons that leave a list (back, the dashboard) stand in the bar above it, never among its rows.",
      "Filter and sort are two menus; a list opens on what is unfinished.",
    ],
    tokens: ["--shell-list-bg", "--nav-icon-indigo", "--sidebar-hover-bg", "--sidebar-selected-bg", "--motion-flight"],
    live: [{ entry: "blocks/NavRail", story: "The app's places" }, { entry: "blocks/NavList", story: "A project: works by plan, then conversations" }],
  },
  {
    id: "korean-typography",
    title: "Korean typography",
    summary: "Korean wraps between words (keep-all), never inside one; long unbroken tokens such as paths and URLs still wrap instead of overflowing.",
    rules: [
      "Set each text block’s lang to ko for Hangul, ja for kana, or und for Han alone, otherwise inheriting the UI language so Korean wraps by word, other languages wrap normally, and long tokens can wrap anywhere.",
      "Never add word-break overrides per component; write copy that fits instead.",
      "Check every screen in KO: labels are often longer and particles attach to words.",
    ],
    tokens: ["--font-body", "--typo-body-size", "--line-height-body"],
    live: [{ entry: "blocks/QueuedMessage", story: "Long unbroken token" }],
    demo: () => <KoreanWrapping />,
  },
  {
    id: "text-selection",
    title: "Text selection",
    summary: "Dragging never selects App chrome; only content selects: conversation messages, documents, the viewer's files and web pages.",
    rules: [
      "The shell defaults to user-select: none (tokens.css); never add per-component user-select for chrome.",
      "Content primitives mark their root data-selectable: MessageRow body, QueuedMessage, MarkdownContent, the DocumentEditor page, DocumentReader, ChangedLineDiff lines. Every pre selects (code frames, the approval command frame, ArtifactPreviewPre).",
      "Inputs, textareas and contenteditable keep native selection; buttons and tabs stay chrome inside content.",
      "Chrome text the user must copy (an ID, a URL, a log value) gets a CopyButton, not drag selection.",
    ],
    tokens: [],
    live: [{ entry: "blocks/MessageRow", story: "Completed turns" }, { entry: "blocks/MarkdownContent", story: "Code frame with copy" }, { entry: "blocks/SidebarShell", story: "Default" }],
  },
  {
    id: "settings-layout",
    title: "Settings layout",
    summary: "A settings page is a column of sections: the section header sits above its card (outside the surface), fields inside the card follow one spacing ramp.",
    rules: [
      "Header to card is tight (--settings-section-header-gap); card to the next header is far (--settings-section-gap).",
      "Inside a card: label → description (copy gap), description → control, field → field.",
      "A section header that only repeats the page title is dropped.",
      "The desktop app shows settings in a window of its own (SettingsShell windowed): page title, section titles and cards share one left edge, a hairline separates the items of a card, and a page's Save bar runs the full width of the pane.",
    ],
    tokens: ["--settings-section-header-gap", "--settings-section-gap", "--settings-section-padding", "--settings-field-gap", "--settings-field-copy-gap", "--settings-field-control-gap"],
    live: [{ entry: "blocks/FormSection", story: "Stacked sections (header belongs to the card below)" }, { entry: "blocks/SettingsShell", story: "Start-aligned page (narrow PageContainer)" }],
    demo: () => <SettingsRamp />,
  },
  {
    id: "drag-drop",
    title: "Drag and drop feedback",
    summary: "Dragging opens a one-row slot where the item lands (insert) or rings the target (group); drop zones are measured on layout boxes so feedback never moves them.",
    rules: [
      "Rows are 25% before, 50% group or inside, 25% after; rows that cannot combine split 50/50.",
      "Hysteresis (4px) and a 150ms dwell before group keep the zone from flickering.",
      "Use NavDropScope, NavDropTarget and CollapsibleList; reduced motion shows the line without moving rows.",
    ],
    tokens: ["--motion-scale-lift", "--shadow-drag-lift", "--drop-clip-margin", "--z-drop-indicator"],
    live: [{ entry: "blocks/NavDropTarget", story: "Drag and drop (interactive)" }, { entry: "blocks/SortableCardList", story: "Reorder with lift" },
      { entry: "blocks/StepSortableList", story: "Multiple chains" }],
    demo: () => <DropZoneDiagram />,
  },
  {
    id: "queued-message",
    title: "Queued messages",
    summary: "Follow-ups sent while a turn runs appear in the conversation as dashed user bubbles, in order, and resolve into the real message when delivered.",
    rules: [
      "The conversation is the only queue surface; the composer does not list queued messages.",
      "Show position when several wait; failed sends stay in place with retry and delete.",
      "Delivery resolves the bubble in place; a fresh send flies from the composer.",
    ],
    tokens: ["--user-message-bg", "--border-hairline", "--motion-slow"],
    live: [{ entry: "blocks/QueuedMessage", story: "Several with positions" }, { entry: "blocks/QueuedMessage", story: "Delivery" }, { entry: "blocks/QueuedMessage", story: "Failed" }],
  },
];

export const PATTERN_IDS = PATTERNS.map((pattern) => pattern.id);
