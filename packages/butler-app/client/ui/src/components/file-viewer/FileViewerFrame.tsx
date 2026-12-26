import { useEffect, useState, type ReactNode } from "react";
import { appCopy } from "@/app/copy";
import { ArrowLeft, Box, Button, ButtonContainer, IconButton, OverflowActionMenu, PageContainer, ScrollArea, Separator, Stack, Tooltip, Typo, X, type OverflowActionMenuItem } from "@/butler-ds";

export const FILE_VIEWER_PAGE_ID = "file-viewer-page";

/** Below this header width the actions show as icons (with tooltips) so name, actions and close keep one row. */
const COMPACT_HEADER_WIDTH = 480;
/** Below this header width, more than MAX_HEADER_CONTROLS controls fold into one ⋯ so the title keeps its width. */
const FOLD_HEADER_WIDTH = 720;
const MAX_HEADER_CONTROLS = 3;

/** Below this header width the main action is an icon, so the title keeps its width. */
const PRIMARY_LABEL_WIDTH = 854;

export interface FileViewerAction {
  id: string;
  label: string;
  /** Names the target too ("저장하기: 릴리스-노트.md"). */
  ariaLabel?: string;
  /** The icon button's tooltip when it says more than the label. */
  tooltip?: string;
  icon: ReactNode;
  /** Show the icon beside the label in the wide header too. */
  labelIcon?: boolean;
  /** Keep this action an icon button at every header width. */
  iconOnly?: boolean;
  disabled?: boolean;
  /** Why a disabled action is unavailable: the labelled button's tooltip. With a reason that button stays focusable (aria-disabled); the icon button does only if `tooltip` is set too. */
  disabledReason?: string;
  /** The header's main action: its label shows only where there is room, and it stays visible when the others fold into ⋯. */
  primary?: boolean;
  /** The action opens a panel at its button: whether the panel is open. */
  expanded?: boolean;
  run: (trigger?: HTMLElement) => void;
}

/**
 * The open file's row: its name and "size · time" (both truncate), then its actions and close, which never wrap
 * or shrink. In a narrow pane the actions are icon buttons with tooltips and the leading control (a version
 * select) moves to its own line under the row.
 */
export function FileViewerHeader({ title, meta, leading, actions = [], onClose, onBack }: {
  title: string; meta?: string; leading?: ReactNode; actions?: FileViewerAction[]; onClose?: () => void;
  /** Back to the chat (the viewer took the whole workspace). */
  onBack?: () => void;
}) {
  const [node, ref] = useState<HTMLDivElement | null>(null);
  const size = useHeaderSize(node);
  const compact = size === "compact";
  // A compact header puts the leading control on its own line, so it takes no room here.
  const folded = (compact || size === "narrow") && actions.length + Number(size === "narrow" && Boolean(leading)) > MAX_HEADER_CONTROLS;
  // A disabled action keeps its button and tooltip; the ⋯ menu holds only runnable actions.
  const shown = folded ? actions.filter((action) => action.primary || action.disabled) : actions;
  return <>
    <div ref={ref}>
      <Box paddingX="2xl" paddingY="md" data-test-class="file-viewer-header" data-compact={compact || undefined}>
        <Stack gap="sm"><Stack align="row" cross="center" gap="md" wrap={false}>
          {onBack ? <FileViewerBackButton onBack={onBack} /> : null}
          <Stack gap="none" grow basis="0" minWidth="0">
            <Typo.PanelTitle as="h2" truncate>{title}</Typo.PanelTitle>
            {meta ? <Typo.Caption tone="secondary" truncate>{meta}</Typo.Caption> : null}
          </Stack>
          {compact ? null : leading}
          <ButtonContainer size={compact ? "icon-sm" : "sm"} wrap={false} shrink={false}>
            {shown.map((action) => {
              // A disabled action whose tooltip says why stays focusable, so the tooltip can be read.
              const reason = action.disabled ? action.disabledReason : undefined;
              if (compact || action.iconOnly || (action.primary && size !== "wide")) {
                // The icon button's tooltip is `tooltip` or the label, so only `tooltip` can say why.
                const explained = reason && action.tooltip;
                return <IconButton key={action.id} label={action.tooltip ?? action.label} aria-label={action.ariaLabel ?? action.label} data-test-class={`file-viewer-${action.id}`}
                  aria-haspopup={action.expanded === undefined ? undefined : "dialog"} aria-expanded={action.expanded}
                  aria-disabled={explained ? true : undefined} disabled={!explained && action.disabled} onClick={(event) => action.run(event.currentTarget)}>{action.icon}</IconButton>;
              }
              return <Tooltip key={action.id} label={reason} wrap><Button size="sm" variant="outline" iconStart={action.labelIcon ? action.icon : undefined} text={action.label}
                aria-label={action.ariaLabel} data-test-class={`file-viewer-${action.id}`}
                aria-haspopup={action.expanded === undefined ? undefined : "dialog"} aria-expanded={action.expanded}
                aria-disabled={reason ? true : undefined} disabled={!reason && action.disabled} onClick={(event) => action.run(event.currentTarget)} /></Tooltip>;
            })}
            {folded ? <OverflowActionMenu items={foldedActions(actions)} label={appCopy.browser.more} /> : null}
            {onClose ? <FileViewerCloseButton onClose={onClose} /> : null}
          </ButtonContainer>
        </Stack>{compact ? leading : null}</Stack>
      </Box>
    </div>
    <Separator space="none" />
  </>;
}

function foldedActions(actions: FileViewerAction[]): OverflowActionMenuItem[] {
  return actions.filter((action) => !action.primary && !action.disabled).map((action) => ({ icon: action.icon, label: action.label, onSelect: () => action.run() }));
}

/** Back to the chat, at the start of the open file's title row (the viewer took the whole workspace). */
export function FileViewerBackButton({ onBack }: { onBack: () => void }) {
  return <IconButton label={appCopy.fileViewer.backToChat} data-test-class="file-viewer-back" onClick={onBack}><ArrowLeft size="md" /></IconButton>;
}

/** Closes the open file, at the end of its title row. */
export function FileViewerCloseButton({ onClose }: { onClose: () => void }) {
  return <IconButton label={appCopy.fileViewer.close} data-test-class="file-viewer-close" onClick={onClose}><X size="md" /></IconButton>;
}

type HeaderSize = "compact" | "narrow" | "medium" | "wide";

export function useHeaderSize(node: HTMLElement | null): HeaderSize {
  const [size, setSize] = useState<HeaderSize>("wide");
  useEffect(() => {
    if (!node) return;
    const observer = new ResizeObserver(([entry]) => {
      const width = entry!.contentRect.width;
      setSize(width < COMPACT_HEADER_WIDTH ? "compact" : width < FOLD_HEADER_WIDTH ? "narrow" : width < PRIMARY_LABEL_WIDTH ? "medium" : "wide");
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [node]);
  return size;
}

/** A fixed title band over the page: the row at the page's reading insets, then a hairline. */
export function FileViewerTitleBand({ children, width = "full" }: { children: ReactNode; width?: "full" | "narrow" }) {
  return <><PageContainer width={width} gutter="2xl"><Box paddingX="2xl" paddingY="md">{children}</Box></PageContainer><Separator space="none" /></>;
}

/**
 * The file at the pane's full width. A frame (a page Butler made, an HTML file, a PDF) fills the pane edge to
 * edge and scrolls itself; any other file flows in the pane's one scroll with 48px insets and page-end spacing
 * (PageContainer gutter plus Box padding).
 */
export function FileViewerPage({ children, frame = false }: { children: ReactNode; frame?: boolean }) {
  if (frame) return <Stack fill gap="none" id={FILE_VIEWER_PAGE_ID} data-test-class="file-viewer-page">{children}</Stack>;
  return <ScrollArea fill dataTestClass="file-viewer-scroll">
    <PageContainer width="full" gutter="2xl" id={FILE_VIEWER_PAGE_ID} data-test-class="file-viewer-page">
      <Box paddingY="2xl"><Box padding="2xl">{children}</Box></Box>
    </PageContainer>
  </ScrollArea>;
}
